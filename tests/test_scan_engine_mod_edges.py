import json
from pathlib import Path
import tempfile
import unittest
from unittest import mock

from tools.layering import rust_text, scan_engine_mod_edges as scan

LIB = """\
use mod_api::{Flow, HookId, Host};
use dusk_mod_runtime::attachments::Holder;
// mod_api::InComment is not code
const S: &str = "mod_api::InString";
struct Game<'a> { level: u8, items: &'a [u8] }
impl Host for Game<'_> {}
pub mod game;
fn fire(game: &mut Game<'_>) -> Flow {
    if mod_api::__private::listened(HookId::BlockDrops) {
        game.native_drops();
    }
    Flow::Continue
}
#[cfg(test)]
mod tests {
    #[test]
    fn mods() { mod_api::testing::with_mods(Default::default(), || ()); }
}
#[cfg(test)]
mod more_tests;
"""

MODDING = """\
impl super::Game<'_> {
    pub(in crate::game) fn native_drops(&mut self) {
        let _ = self.level;
        self.private_helper();
        mod_api::__private::install(Default::default());
    }
}
"""


def package(name, path, deps=(), lib=None):
    return {
        "name": name,
        "manifest_path": f"{path}/Cargo.toml",
        "targets": [{"name": lib or name.replace("-", "_"), "kind": ["lib"], "src_path": f"{path}/src/lib.rs"}],
        "dependencies": [{"name": d, "kind": k, "path": f"/x/{d}"} for d, k in deps],
    }


class ScanTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.root = Path(self.dir.name).resolve()
        files = {
            "crates/dusk-client/Cargo.toml": "[package]\nname = \"dusk-client\"\n\n[dependencies]\n"
                                                "dusk-mod-api = { path = \"x\" }\ndusk-mod-runtime = 1\n",
            "crates/dusk-client/src/lib.rs": LIB,
            "crates/dusk-client/src/more_tests.rs": "fn t() { mod_api::Flow::Continue; }\n",
            "crates/dusk-client/src/game.rs": "impl Game<'_> { fn private_helper(&self) {} }\n",
            "crates/dusk-client/src/game/modding/drops.rs": MODDING,
            "crates/dusk-mod-api/Cargo.toml": "[package]\nname = \"dusk-mod-api\"\n",
            "crates/dusk-mod-api/build.rs": "fn main() {}\n",
            "crates/dusk-mod-api/src/lib.rs": "pub struct Flow;\nstatic TABLE: Vec<u8> = Vec::new();\n"
                                                 "include!(concat!(env!(\"OUT_DIR\"), \"/mod_api_generated.rs\"));\n",
            "crates/dusk-mod-api/src/types.rs": "pub struct BlockPos(pub i32);\n",
            "tools/layers.json": json.dumps({"crates": {"dusk-client": "engine", "dusk-mod-api": "platform",
                                                        "dusk-mod-runtime": "engine"},
                                             "allowed": ["dusk-client -> dusk-mod-api"]}),
        }
        for path, text in files.items():
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            (self.root / path).write_text(text)
        packages = [
            package("dusk-client", self.root / "crates/dusk-client",
                    [("dusk-mod-api", None), ("dusk-mod-runtime", None)]),
            package("dusk-mod-api", self.root / "crates/dusk-mod-api", [("dusk-core", None)], "mod_api"),
            package("dusk-mod-runtime", self.root / "crates/dusk-mod-runtime"),
        ]
        patches = [mock.patch.object(scan, "ROOT", self.root), mock.patch.object(scan, "metadata", lambda: packages),
                   mock.patch.object(scan, "git_head", lambda: "0" * 40)]
        for p in patches:
            p.start()
            self.addCleanup(p.stop)
        self.result = scan.scan()

    def tearDown(self):
        self.dir.cleanup()

    def edges(self, file):
        return [(e["line"], e["kind"], e["path"], e["test"]) for e in self.result["edges"]
                if e["file"] == f"crates/dusk-client/src/{file}"]

    def test_finds_uses_impls_calls_and_skips_comments_and_strings(self):
        found = self.edges("lib.rs")
        self.assertIn((1, "use", "mod_api::Flow", False), found)
        self.assertIn((2, "use", "dusk_mod_runtime::attachments::Holder", False), found)
        self.assertIn((6, "impl", "mod_api::Host", False), found)
        self.assertIn((9, "call", "mod_api::__private::listened", False), found)
        self.assertFalse([e for e in found if "InComment" in e[2] or "InString" in e[2]])

    def test_marks_test_items_and_test_modules(self):
        self.assertIn((17, "call", "mod_api::testing::with_mods", True), self.edges("lib.rs"))
        self.assertEqual([(1, "type", "mod_api::Flow::Continue", True)], self.edges("more_tests.rs"))

    def test_strands_come_from_the_rules(self):
        by_path = {e["path"]: e["strand"] for e in self.result["edges"]}
        self.assertEqual("hooks", by_path["mod_api::__private::listened"])
        self.assertEqual("host", by_path["mod_api::Host"])
        self.assertEqual("attachments", by_path["dusk_mod_runtime::attachments::Holder"])
        self.assertEqual("loading", by_path["mod_api::__private::install"])

    def test_manifest_edges_carry_their_line_and_layer(self):
        rows = [(e["dep"], e["line"], e["layer_exception"]) for e in self.result["manifest_edges"]]
        self.assertEqual([("dusk-mod-api", 5, True), ("dusk-mod-runtime", 6, False)], rows)

    def test_move_set_reports_impls_inbound_and_private_items(self):
        drops = self.result["move_set"]["crates/dusk-client/src/game/modding/drops.rs"]
        self.assertEqual((1, "loading"), (drops["inherent_impls"], drops["strand"]))
        self.assertIn("fn:private_helper", drops["outbound"])
        inbound = [(e["file"], e["name"]) for e in self.result["inbound"]]
        self.assertEqual([], inbound)  # lib.rs is outside game/, so its call isn't a game-tree reference

    def test_vocabulary_separates_plain_files_from_blockers(self):
        files = {Path(f["file"]).name: f for f in self.result["vocabulary"]["files"]}
        self.assertTrue(files["types.rs"]["pure"])
        self.assertFalse(files["lib.rs"]["pure"])
        self.assertEqual([3], files["lib.rs"]["generated_include"])
        self.assertEqual([2], files["lib.rs"]["state"])

    def test_the_scan_is_deterministic(self):
        self.assertEqual(json.dumps(self.result, sort_keys=True), json.dumps(scan.scan(), sort_keys=True))

    def test_map_writes_the_tables_to_the_given_file_and_no_committed_page(self):
        page = self.root / "docs/layering/mod-host-map.md"
        page.parent.mkdir(parents=True)
        page.write_text("hand-written\n")
        out = self.root / "target/layering/tables.md"
        self.assertEqual(0, scan.main(["--map", str(out)]))
        tables = out.read_text()
        self.assertTrue(tables.startswith(f"# Mod-host map tables at {'0' * 40}\n"))
        self.assertIn("dusk-mod-api", tables)
        self.assertEqual("hand-written\n", page.read_text())


class RustTextTest(unittest.TestCase):
    def test_use_trees_flatten_with_aliases_and_globs(self):
        self.assertEqual([(("a", "B"), "C"), (("a", "d"), None), (("a",), "a")],
                         rust_text.use_leaves("a::{B as C, d::*, self}"))

    def test_blanking_keeps_offsets_and_lifetimes(self):
        text = "fn f<'a>(x: &'a str) { let c = '}'; } /* } */ \"}\""
        code = rust_text.blank(text)
        self.assertEqual(len(text), len(code))
        self.assertIn("<'a>", code)
        self.assertEqual(1, code.count("}"))


if __name__ == "__main__":
    unittest.main()
