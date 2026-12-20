//! Every built-in address of an outside service vanilla doesn't contact, in one place
//! (docs/layers.md#built-in-addresses). `tools/check_addresses.py` keeps new ones from going
//! anywhere else.
//!
//! This is a Dusk-layer crate: the engine and the platform never depend on it. Platform code
//! that talks to a service gets the address passed in from a Dusk crate.

/// Dusk's official survival server (SMP), offered once at the top of the server list by the
/// game and the launcher (`launcher/links.json` may name another). Its SRV record leads to the
/// port.
pub const OFFICIAL_SERVER: &str = "play.playdusk.dev";

/// The official server's earlier addresses: the game and the launcher move a server list's
/// entries for them to [`OFFICIAL_SERVER`], once. A move appends the old address here (and to
/// `official_server_previous` in `launcher/links.json`).
pub const OFFICIAL_SERVER_PREVIOUS: &[&str] = &["dusk.bunchy7s.dev"];

/// Afri-Network, a partner server the game added once below the official server (#9299) until
/// the partnership ended: kept so the game can take back out the entry it added.
pub const WITHDRAWN_PARTNER_SERVER: &str = "afri-network.co.za";

/// [`OFFICIAL_SERVER`] with the port its SRV record gives, for askers that don't look SRV up
/// (the telemetry server's status checks).
pub const OFFICIAL_SERVER_STATUS: &str = "play.playdusk.dev:24454";

/// Dusk's website, where the launcher is downloaded: the game started without its prepared
/// files sends the player there.
pub const WEBSITE: &str = "https://playdusk.dev";

/// The launcher's download page, named when the game refuses a folder the launcher never
/// registered (a launcher too old to register it).
pub const LAUNCHER_DOWNLOAD: &str = "https://playdusk.dev/download";

/// Minecraft's product links, offered by the official build's Mods screen.
pub const MINECRAFT_WEBSITE: &str = "https://minecraft.net";
pub const MINECRAFT_ISSUES: &str = "https://bugs.mojang.com";

/// Microsoft's family settings page, linked when Xbox Live refuses a sign-in as a child account.
pub const MICROSOFT_FAMILY: &str = "https://account.microsoft.com/family";

/// The GitHub repository whose main branch is trusted for prebuilt native-mod base commits.
pub const DUSK_GITHUB_REPO: &str = "dusk-rust/dusk";

/// Dusk's license and issue tracker, offered by the official build's Mods screen.
pub const LICENSE: &str = "https://github.com/dusk-rust/dusk/blob/main/LICENSE";
pub const ISSUES: &str = "https://github.com/dusk-rust/dusk/issues";
/// The launcher's README, linked from its settings.
pub const LAUNCHER_README: &str =
    "https://github.com/dusk-rust/dusk/blob/main/launcher/README.md";

/// This repository under its pre-GitHub host, with the separator GitLab puts after the
/// project (`/-/blob/...`): the signed release list still carries `links.docs` in this
/// form, and the launcher moves such links to [`GITHUB_REPO_PREFIX`].
pub const GITLAB_REPO_PREFIX: &str = "https://gitlab.com/dusk-rust/dusk/-/";

/// This repository on GitHub, with scheme and trailing slash: where
/// [`GITLAB_REPO_PREFIX`] links move to.
pub const GITHUB_REPO_PREFIX: &str = "https://github.com/dusk-rust/dusk/";

/// Modpack file hosts, including GitHub's release redirects and the loader's Maven repository.
/// The launcher and porting CLI pass this policy to the platform's checked downloader.
pub const MODPACK_DOWNLOAD_HOSTS: &[&str] = &[
    "cdn.modrinth.com",
    "github.com",
    "raw.githubusercontent.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "gitlab.com",
    "maven.neoforged.net",
];

/// The cosmetics service: cosmetics, emotes, "Show me as a Dusk player"
/// (`DUSK_COSMETICS_API` overrides it).
pub const COSMETICS_API: &str = "https://cosmetics2.playdusk.dev";

/// The telemetry ingest server (`crates/dusk-telemetry-server`): opt-in telemetry, the
/// "I'm playing" ping, benchmark uploads (`DUSK_TELEMETRY_URL` overrides it).
pub const TELEMETRY: &str = "https://telemetry.playdusk.dev";

/// The performance viewer page a saved capture opens in (`DUSK_PERF_VIEWER` overrides it).
pub const PERF_VIEWER: &str = "https://playdusk.dev/perf";

/// The capture upload API behind Share (`DUSK_PERF_CAPTURES` overrides it).
pub const PERF_CAPTURES: &str = "https://playdusk.dev/api/perf/captures";

/// Public STUN servers for Play with Friends' NAT discovery: two independent operators, so one
/// outage doesn't break discovery (`DUSK_STUN_SERVERS` overrides them).
pub const STUN_SERVERS: &[&str] = &["stun.cloudflare.com:3478", "stun.l.google.com:19302"];

/// Play with Friends' troubleshooting page, shown to hosts nobody can reach.
pub const FRIENDS_HELP: &str =
    "https://github.com/dusk-rust/dusk/blob/main/docs/play-with-friends.md#troubleshooting";

/// Dusk community invite used by launcher defaults.
pub const COMMUNITY_DISCORD: &str = "https://discord.gg/playdusk";

/// The sponsoring hosting provider’s referral page.
pub const HOSTING_PARTNER: &str = "https://my.sculkhosting.com/ref/dusk";

/// The official cosmetics shop.
pub const SHOP: &str = "https://playdusk.dev/shop";

/// The official launcher installer's product home.
pub const LAUNCHER_ABOUT: &str = "https://playdusk.dev";

/// Cargo's canonical source identity for the crates.io registry.
pub const CARGO_CRATES_IO_SOURCE: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// Where Dusk's signed lists and the files they pin are fetched from, tried in order: URL
/// templates with `{tag}` and `{file}` (`dusk_release_sign::dist::fill`). The lists name their
/// own bases; these are where a client finds the lists.
pub const DIST_BASES: &[&str] = &["https://dl.playdusk.dev/{tag}/{file}"];

/// The pinned dusk-mixins archive the launcher downloads for `[[native.mixin]]` builds.
pub const DUSK_MIXINS_SOURCE: &str =
    "https://codeload.github.com/dusk-rust/dusk-mixins/tar.gz";

/// Where the fork publishes each game build's mod SDK (`sdk-<build id>`) and the game releases
/// whose `sdk.json` names their build; a release's tag and file follow. `DUSK_SDK_BASE`
/// overrides it.
pub const SDK_RELEASES: &str = "https://github.com/dusk-rust/dusk/releases/download";
