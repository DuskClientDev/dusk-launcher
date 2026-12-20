/// The release assets of each system Dusk ships for: (OS, architecture, the game, the launcher).
/// game-build.yml builds the game's, nightly-build.yml signs and publishes them, and launcher.yml
/// builds the launcher's (`platform_assets_are_published`).
pub const PLATFORMS: [(&str, &str, &str, &str); 5] = [
    (
        "linux",
        "x86_64",
        "dusk-linux-x86_64.tar.gz",
        "dusk-launcher-linux-x86_64.tar.gz",
    ),
    (
        "macos",
        "aarch64",
        "dusk-macos-arm64.zip",
        "dusk-launcher-macos-arm64.zip",
    ),
    // Intel Macs (arismoko/dusk#1161).
    (
        "macos",
        "x86_64",
        "dusk-macos-x64.zip",
        "dusk-launcher-macos-x64.zip",
    ),
    (
        "windows",
        "x86_64",
        "dusk-windows-x64.zip",
        "dusk-launcher-windows-x64.zip",
    ),
    (
        "windows",
        "aarch64",
        "dusk-windows-arm64.zip",
        "dusk-launcher-windows-arm64.zip",
    ),
];
