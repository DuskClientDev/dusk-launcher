"""Crate renames must not rename player data paths or the separate registry repo."""
from contextlib import redirect_stdout
import importlib.util
import io
from pathlib import Path
import shutil
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("rename_crate", Path(__file__).resolve().parents[1] / "tools/rename_crate.py")
rename = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rename)


class RenameCrateTests(unittest.TestCase):
    def test_manifest_and_crate_paths_change_without_touching_player_paths(self):
        source = '''[package]
name = "dusk-mods"
[dependencies]
dusk-mods = { path = "../dusk-mods" }
[dev-dependencies.dusk-mods]
path = "../crates/dusk-mods"
# Put files in dusk-mods/ and enable them in dusk-mods.txt.
'''
        expected = '''[package]
name = "dusk-mod-package"
[dependencies]
dusk-mod-package = { path = "../dusk-mod-package" }
[dev-dependencies.dusk-mod-package]
path = "../crates/dusk-mod-package"
# Put files in dusk-mods/ and enable them in dusk-mods.txt.
'''
        self.assertEqual(rename.rewrite("crates/dusk-mods/Cargo.toml", source), expected)
        self.assertEqual(rename.destination("crates/dusk-mods/tests/file.hmod"),
                         "crates/dusk-mod-package/tests/file.hmod")
        self.assertEqual(rename.destination("crates/dusk-mods-other/src/lib.rs"),
                         "crates/dusk-mods-other/src/lib.rs")
        self.assertEqual(rename.rewrite("crates/dusk-mod-registry/tests/submit.rs", '../dusk-mods/tests/index'),
                         '../dusk-mod-package/tests/index')

    def test_rust_library_identifiers_and_link_arguments_change(self):
        source = '''use dusk_mods::{Content, Side};
mod dusk_mods { fn fixture() {} }
let link = "dusk_mods={}";
let module = dusk_mods::Package;
fn dusk_mods_test_name() {}
let folder = "dusk-mods";
let registry = "https://github.com/DuskClientDev/dusk-launcher-mods";
'''
        expected = '''use dusk_mod_package::{Content, Side};
mod dusk_mod_package { fn fixture() {} }
let link = "dusk_mod_package={}";
let module = dusk_mod_package::Package;
fn dusk_mods_test_name() {}
let folder = "dusk-mods";
let registry = "https://github.com/DuskClientDev/dusk-launcher-mods";
'''
        self.assertEqual(rename.rewrite("launcher/src/native_mods/prebuilt.rs", source), expected)

    def test_generated_manifest_packages_do_not_rename_player_or_negative_strings(self):
        source = '''for name in [
    "dusk-mods",
] { let dependency = path_dep(&format!("../{name}")); }
let folder = "dusk-mods";
assert!(!dependencies.contains_key("dusk-mods"));
'''
        expected = '''for name in [
    "dusk-mod-package",
] { let dependency = path_dep(&format!("../{name}")); }
let folder = "dusk-mods";
assert!(!dependencies.contains_key("dusk-mods"));
'''
        self.assertEqual(rename.rewrite("launcher/src/native_mods/api.rs", source), expected)
        self.assertEqual(rename.rewrite("launcher/src/export.rs", source), source)

    @unittest.skipUnless(shutil.which("rustfmt"), "requires rustfmt")
    def test_verify_rejects_an_unchanged_file_that_still_needs_the_mapping(self):
        with TemporaryDirectory() as directory, patch.object(rename, "ROOT", Path(directory)):
            crate = rename.ROOT / rename.OLD_PATH
            crate.mkdir(parents=True)
            (crate / "Cargo.toml").write_text('[package]\nname = "dusk-mods"\n')
            consumer = rename.ROOT / "consumer.rs"
            consumer.write_text("use dusk_mods::Manifest;\n")
            rename.run("git", "init", "-q")
            rename.run("git", "add", "--", rename.OLD_PATH, "consumer.rs")
            rename.run("git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                       "commit", "-qm", "Baseline")
            rename.run("git", "mv", rename.OLD_PATH, rename.NEW_PATH)
            (rename.ROOT / rename.NEW_PATH / "Cargo.toml").write_text(
                '[package]\nname = "dusk-mod-package"\n', newline="\n")
            with self.assertRaisesRegex(AssertionError, "unexpected content change: consumer.rs"):
                rename.verify("HEAD")
            consumer.write_text("use dusk_mod_package::Manifest;\n", newline="\n")
            with redirect_stdout(io.StringIO()):
                rename.verify("HEAD")

    def test_book_filters_and_translations_obey_the_boundary(self):
        source = '{{#include ../../crates/dusk-mods/src/lib.rs}}\n(crates/dusk-mods)\ncrates/dusk-mods/**\n'
        expected = '{{#include ../../crates/dusk-mod-package/src/lib.rs}}\n(crates/dusk-mod-package)\ncrates/dusk-mod-package/**\n'
        self.assertEqual(rename.rewrite("docs/modding/src/reference.md", source), expected)
        translation = '{"native.mods": "In dusk-mods; internal type dusk_mods::Package"}'
        self.assertEqual(rename.rewrite("crates/dusk-client/assets/dusk/lang/en_us.json", translation), translation)
        self.assertEqual(rename.rewrite("roadmap/roadmap.toml", 'dev = "dusk-mods/native/"'),
                         'dev = "dusk-mods/native/"')


if __name__ == "__main__":
    unittest.main()
