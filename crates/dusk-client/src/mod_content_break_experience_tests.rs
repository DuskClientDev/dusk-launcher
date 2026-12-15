use super::*;

/// A content block that copies an experience-dropping template drops the template's
/// experience (`DropExperienceBlock(xpRange)`, the sculk sensor's constant 5), not none.
#[test]
#[ignore = "daily"]
fn a_templated_block_drops_its_templates_experience() {
    use dusk_core::random::LegacyRandom;
    use dusk_world::level::removal::{BreakExperience, break_experience};
    let Some(base) = prepared() else {
        return;
    };
    let scratch = std::env::temp_dir().join(format!("dusk-content-xp-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    let m = folder_mod(
        &scratch.join("mod"),
        &[
            ("dusk-mod.toml", &manifest("xptest", "")),
            (
                "data/xptest/dusk/block/ore.json",
                r#"{"template":"minecraft:diamond_ore"}"#,
            ),
            (
                "data/xptest/dusk/block/sensor.json",
                r#"{"template":"minecraft:sculk_sensor"}"#,
            ),
            (
                "data/xptest/dusk/block/plain.json",
                r#"{"template":"minecraft:stone"}"#,
            ),
            (
                "data/xptest/dusk/block/cage.json",
                r#"{"template":"minecraft:spawner"}"#,
            ),
        ],
    );
    let root = resource_root_fixture(&base, Path::new(""), &[m], &scratch.join("cache")).unwrap();
    let assets = Assets::load(&root).unwrap();
    let facts = BlockFacts::load(&root, assets.registry).unwrap();
    // DiamondOre: DropExperienceBlock(UniformInt.of(3, 7)); sculk sensor: ConstantInt.of(5).
    assert_eq!(
        facts.experience("xptest:ore"),
        Some(BreakExperience::Uniform(3, 7))
    );
    assert_eq!(
        facts.experience("xptest:sensor"),
        Some(BreakExperience::Constant(5))
    );
    assert_eq!(facts.experience("xptest:plain"), None);
    // A spawner copy is a spawner: its draw, and the Silk Touch exception keyed on it.
    assert_eq!(
        facts.experience("xptest:cage"),
        Some(BreakExperience::Spawner)
    );
    // Mined, the copy draws as diamond ore does: nextInt(5) + 3, every time in 3..=7.
    let (mut a, mut b) = (LegacyRandom::new(42), LegacyRandom::new(42));
    for _ in 0..50 {
        let copy = break_experience(&mut a, facts.experience("xptest:ore")).unwrap();
        let ore = break_experience(&mut b, facts.experience("minecraft:diamond_ore")).unwrap();
        assert_eq!(copy, ore);
        assert!((3..=7).contains(&copy), "{copy}");
    }
    let _ = fs::remove_dir_all(&scratch);
}
