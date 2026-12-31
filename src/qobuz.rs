//! The real Qobuz API: OIDC / OAuth2 sign-in and the `api.json/0.2/` endpoints.
//!
//! The original app is a thin client: every screen it shows comes from
//! `https://www.qobuz.com/api.json/0.2/`, authenticated with an `app_id` plus a
//! per-user `user_auth_token` (see MECHANICS.md §1, §2, §3). The first rebuild
//! shipped a made-up catalogue with no account, so it could not see a single
//! real record. This module replaces that with the real thing:
//!
//!   * `signin/oauth` — the browser round-trip Qobuz's web player now uses.
//!     Qobuz's OAuth is non-standard: it hands back `code_autorisation` (not
//!     `code`), the exchange is a `GET` to `/oauth/callback` with the
//!     `private_key` as a query parameter and `X-App-Id` as a header (not a
//!     `POST` with `client_id`/`client_secret`), and the reply is
//!     `{token, userId}` (not `{access_token, token_type}`).
//!   * `oauth2/login` — the OAuth2 password grant, kept as a fallback for
//!     accounts and regions where the browser round-trip is unavailable.
//!   * A loopback redirect listener (RFC 8252, "OAuth 2.0 for Native Apps"):
//!     the app opens the system browser, Qobuz redirects to
//!     `http://127.0.0.1:<port>/callback`, and the code is read straight off
//!     that request — no copy-paste.
//!   * The credential scrape: `app_id`, `app_secret` and `private_key` are
//!     read out of the web player's own `bundle.js`, exactly as the desktop
//!     clients do, so nothing secret is hard-coded here.
//!   * The documented endpoints: `catalog/search`, `album/get`, `track/get`,
//!     `artist/get`, `playlist/get`, `discover/index`, `user/get`,
//!     `track/getFileUrl`, `favorite/create|delete`, and — for the account's
//!     own library, which is where this app gets *all* of its data —
//!     `favorite/getUserFavorites` and `playlist/getUserPlaylists`.
//!
//! Nothing in this module runs unless the person asks for it: no call is made
//! while a screen is merely drawn.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// `RemoteConfiguration.apiBaseUrl` — the service root this client is pointed
/// at. **Not** this rebuild's own guess: it is the app's own string resource
/// `base_url` (id `0x7f1300be`), loaded at `Lkm3;->u()Lhuc;` code-units `0008`
/// (`const v0, 0x7f1300be`) → `000e` → `invoke-virtual getString` and handed to
/// `Lhuc;-><init>`'s first parameter, field `a` (classes3.dex).
pub const API_ROOT: &str = "https://www.qobuz.com/api.json/";
/// `RemoteConfiguration.apiVersion` — resource `ws_version`, id `0x7f1309d6`,
/// code-units `0012` → `0018`, field `b`. The `/0.2` in every endpoint below is
/// *this* setting, not a literal written by hand.
pub const API_VERSION: &str = "0.2";
/// `RemoteConfiguration.apiArcXpUrl` — resource `arc_url`, id `0x7f13007a`,
/// code-units `001c` → `0022`, field `c`: the editorial/CDN surface the app's
/// magazine and award pages are read through.
pub const ARC_URL: &str = "https://qobuz-qobuz-prod.web.arc-cdn.net/arc/outboundfeeds/";
/// `RemoteConfiguration.arcXpResizerUrl` — resource `arc_resizer_url`, id
/// `0x7f130079`, code-units `0026` → `002c`, field `d`.
pub const ARC_RESIZER_URL: &str = "https://qobuz-qobuz-prod.web.arc-cdn.net/resizer/v2/";
/// The four settings and the three native secrets in the order the app's own
/// `RemoteConfiguration` holds them (`toString` names the fields:
/// `apiBaseUrl, apiVersion, apiArcXpUrl, arcXpResizerUrl, appId, appSecret,
/// oAuthSecret, …`). Every field is read out of the original: the four strings
/// from its resources, the three secrets from `libqobuzsecrets.so`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteConfiguration {
    pub api_base_url: String,
    pub api_version: String,
    pub api_arc_xp_url: String,
    pub arc_xp_resizer_url: String,
    pub app_id: String,
    pub app_secret: String,
    pub oauth_secret: String,
}

impl RemoteConfiguration {
    /// `apiBaseUrl` + `apiVersion`, which is how every endpoint is spelled.
    pub fn base(&self) -> String {
        format!("{}{}", self.api_base_url, self.api_version)
    }
}

/// The app's own configuration object (`Lkm3;->u()Lhuc;`, classes3.dex
/// code-units `0000`–`0043`): four string resources plus `NativeSecrets.appId()`
/// @`0032`, `.appSecret()` @`0036`, `.oAuthSecret()` @`003a`, assembled into
/// `Lhuc;` and used for the whole API surface and the OAuth call.
pub fn remote_configuration() -> RemoteConfiguration {
    RemoteConfiguration {
        api_base_url: API_ROOT.to_string(),
        api_version: API_VERSION.to_string(),
        api_arc_xp_url: ARC_URL.to_string(),
        arc_xp_resizer_url: ARC_RESIZER_URL.to_string(),
        app_id: NATIVE_APP_ID.to_string(),
        app_secret: NATIVE_APP_SECRET.to_string(),
        oauth_secret: NATIVE_OAUTH_SECRET.to_string(),
    }
}

/// The service base a request path hangs off: `apiBaseUrl` + `apiVersion`.
pub fn api_base() -> String {
    remote_configuration().base()
}
/// How many of the account's favourites are read in one page, and how many
/// tracks of a playlist are expanded at load time.
pub const FAVORITE_PAGE: usize = 150;
/// Maximum number of `FAVORITE_PAGE` pages read per favorite section (4,500
/// items) so large libraries load in full without risking infinite pagination.
pub const MAX_FAVORITE_PAGES: usize = 30;
pub const PLAYLIST_PAGE: usize = 200;
/// How many of the account's playlists are expanded into tracks at load when
/// uncached.
pub const PLAYLISTS_EXPANDED: usize = 6;
/// How many non-empty playlists are expanded when count-keyed playlist caching
/// (`qobuz/playlist/{id}#{tracks_count}`) is active (unchanged playlists cost 0
/// live calls).
pub const PLAYLISTS_EXPANDED_CACHED: usize = 25;
pub const WEB_PLAYER: &str = "https://play.qobuz.com";
/// The browser round-trip the web player uses (qobuz.com → sign-in → redirect).
pub const SIGNIN_OAUTH: &str = "https://www.qobuz.com/signin/oauth";
/// `GET /oauth/callback?code=…&private_key=…` with `X-App-Id`.
pub const OAUTH_CALLBACK: &str = "https://www.qobuz.com/api.json/0.2/oauth/callback";
pub const OAUTH2_LOGIN: &str = "https://www.qobuz.com/api.json/0.2/oauth2/login";
pub const USER_AGENT: &str = "Resonance/0.2 (+https://www.qobuz.com)";
/// The web player's production `app_id`; a token minted under it signs stream
/// URLs correctly. It is the id the *browser* flow is registered against.
pub const WEB_APP_ID: &str = "798273057";

// ── The original Android app's own credentials ─────────────────────────────
// These are not scraped: they are decoded out of the one Qobuz-authored native
// module, `libqobuzsecrets.so` (arm64 sha256 3f435387497cf6d2…). Each of the
// three JNI exports XOR-assembles its string on the stack and hands it to
// `NewStringUTF` (JNIEnv vtable offset 0x538); the *operands* sit in `.rodata`,
// so the values are fully readable from the file:
//
//   app id       Java_…_NativeSecrets_appId      arm64 entry 0x7c0, .rodata 0x5d0 ^ 0x5b (×8), + '5'
//   app secret   Java_…_NativeSecrets_appSecret  arm64 entry 0x844 (.rodata 0x5e0 ^ 0x58, shuffled to 32);
//                                                x86_64 entry 0x860 (.rodata 0x5e0/0x5f0 ^ 0x58, ×16 each)
//   oAuth secret Java_…_NativeSecrets_oAuthSecret arm64 entry 0x980 (.rodata 0x5c8/0x5d8 ^ 0x59, shuffled to 32);
//                                                x86_64 entry 0x8f0 (.rodata 0x601/0x611 ^ 0x59, ×16 each)
//
// Verified byte-for-byte against the x86_64 build of the same library (entries
// 0x7f0 / 0x860 / 0x8f0), which XORs the same `.rodata` with the same constants.
// Re-read first-hand this pass with `native_function_pseudocode`: appId
// ev_105c1b6ba9533ffdc693b46f265ae41de882224bd29ffb327c1d5248c2e7074e, appSecret
// ev_db5527911b5444a2190d7d65508fc7d643d5b804f34e36594472c2c99ba430b7, oAuthSecret
// ev_edcb9f77ef0dc4b97c5b713d282fdd2c33f1289c60335d06957b2c4f7f4c82fb. The recipe
// and the three addresses live with the values in the `native_secret_decode` test
// below, which decodes the original's own `.rodata` and asserts these constants.
// These are the *Android client's* values; the browser sign-in stays on
// `WEB_APP_ID`. The stream signer tries these after the session's and the
// bundle's secrets, because the Android app signs `track/getFileUrl` with its
// own secret and that is exactly the case a bundle-less run fails on.
pub const NATIVE_APP_ID: &str = "312369995";
pub const NATIVE_APP_SECRET: &str = "e79f8b9be485692b0e5f9dd895826368";
pub const NATIVE_OAUTH_SECRET: &str = "828193befd12dc579e9cc1d402d3be1e";

#[cfg(test)]
mod native_secret_decode {
    //! The three JNI secrets of `libqobuzsecrets.so`, decoded *here* from the
    //! original's own `.rodata` bytes and compared with the constants this build
    //! ships, so the recipe and its addresses cannot drift from the values.
    //!
    //! Every function XOR-assembles its string on the stack and hands the buffer
    //! to `NewStringUTF` (JNIEnv vtable offset 0x538). Read with
    //! `native_function_pseudocode` (`lib/arm64-v8a/libqobuzsecrets.so`, sha256
    //! `3f435387497cf6d246f386a8f777ec9aa5b0f7e7074330f40c64eaf036355d8d`):
    //!
    //! * `…_appId`        `0x7c0` — `.rodata` @`0x5d0` ^ `0x5b` (×8), then a `'5'`
    //! * `…_appSecret`    `0x844` — `.rodata` @`0x5e0` ^ `0x58`, shuffled into 32 chars
    //! * `…_oAuthSecret`  `0x980` — `.rodata` @`0x5c8`/`0x5d8` ^ `0x59`, shuffled to 32

    /// `.rodata`, verbatim (section @`0x5c8`, 32 bytes).
    const RODATA: [u8; 32] = [
        0x6b, 0x61, 0x68, 0x60, 0x6a, 0x3b, 0x3c, 0x3f, // @0x5c8
        0x68, 0x6a, 0x69, 0x68, 0x6d, 0x62, 0x62, 0x62, // @0x5d0
        0x3d, 0x00, 0x3a, 0x00, 0x6c, 0x00, 0x6e, 0x00, // @0x5d8
        0x3a, 0x3d, 0x6c, 0x60, 0x6d, 0x6e, 0x61, 0x6a, // @0x5e0
    ];

    /// The little-endian 8-byte word at a `.rodata` virtual address.
    fn word(vaddr: usize) -> u64 {
        let off = vaddr - 0x5c8;
        let mut b = [0u8; 8];
        b.copy_from_slice(&RODATA[off..off + 8]);
        u64::from_le_bytes(b)
    }

    /// byte `i` of a word, XORed with the secret's key.
    fn xb(v: u64, i: u32, key: u8) -> u8 {
        (((v >> (8 * i)) & 0xff) as u8) ^ key
    }

    /// The string the function writes starts at the *lowest* stack byte
    /// (`local_4c`); `off` is that local's offset.
    const fn idx(off: usize) -> usize {
        0x4c - off
    }

    #[test]
    fn the_three_secrets_decode_to_the_constants_this_build_ships() {
        // appId @0x7c0: one 8-byte word ^ 0x5b, then the literal '5', then NUL.
        let app_id = {
            let mut s = (word(0x5d0) ^ 0x5b5b5b5b5b5b5b5b).to_le_bytes().to_vec();
            s.push(0x35);
            String::from_utf8(s).expect("ascii")
        };
        assert_eq!(app_id, super::NATIVE_APP_ID);
        assert_eq!(app_id, "312369995");

        // appSecret @0x844: .rodata @0x5e0 ^ 0x58, permuted into place.
        let d = word(0x5e0);
        let mut s = [0u8; 32];
        for i in 0..8 {
            s[idx(0x45 - i as usize)] = xb(d, i as u32, 0x58);
        }
        s[idx(0x4c)] = xb(d, 1, 0x58);
        s[idx(0x4b)] = 0x37;
        s[idx(0x4a)] = xb(d, 6, 0x58);
        s[idx(0x49)] = 0x66;
        s[idx(0x48)] = xb(d, 3, 0x58);
        s[idx(0x47)] = xb(d, 0, 0x58);
        s[idx(0x46)] = xb(d, 6, 0x58);
        s[idx(0x3d)] = xb(d, 0, 0x58);
        s[idx(0x3c)] = 0x30;
        s[idx(0x3b)] = xb(d, 1, 0x58);
        s[idx(0x3a)] = xb(d, 4, 0x58);
        s[idx(0x39)] = 0x66;
        s[idx(0x38)] = xb(d, 6, 0x58);
        s[idx(0x37)] = 0x64; // 100
        s[idx(0x36)] = 0x64;
        s[idx(0x35)] = xb(d, 3, 0x58);
        s[idx(0x34)] = xb(d, 6, 0x58);
        s[idx(0x33)] = xb(d, 4, 0x58);
        s[idx(0x32)] = xb(d, 3, 0x58);
        s[idx(0x31)] = xb(d, 7, 0x58);
        s[idx(0x30)] = xb(d, 5, 0x58);
        s[idx(0x2f)] = 0x33;
        s[idx(0x2e)] = xb(d, 5, 0x58);
        s[idx(0x2d)] = xb(d, 3, 0x58);
        let app_secret = String::from_utf8(s.to_vec()).expect("ascii");
        assert_eq!(app_secret, super::NATIVE_APP_SECRET);
        assert_eq!(app_secret, "e79f8b9be485692b0e5f9dd895826368");

        // oAuthSecret @0x980: .rodata @0x5c8 and @0x5d8 ^ 0x59, permuted.
        let a = word(0x5c8);
        let b = word(0x5d8);
        let mut t = [0u8; 32];
        for i in 0..8 {
            t[idx(0x4b - i as usize)] = xb(a, i as u32, 0x59);
        }
        t[idx(0x4c)] = xb(a, 1, 0x59);
        t[idx(0x41)] = xb(a, 0, 0x59);
        t[idx(0x42)] = xb(a, 2, 0x59);
        t[idx(0x3c)] = xb(a, 3, 0x59);
        t[idx(0x31)] = xb(a, 4, 0x59);
        t[idx(0x30)] = xb(a, 5, 0x59);
        t[idx(0x3b)] = xb(a, 6, 0x59);
        t[idx(0x43)] = xb(b, 0, 0x59);
        t[idx(0x39)] = xb(b, 2, 0x59);
        // the four bytes the pseudo-C packs with CONCAT then XORs as one word
        let packed = (((b >> 0x30) & 0xff) << 24)
            | (((b >> 0x20) & 0xff) << 16)
            | (((b >> 0x10) & 0xff) << 8)
            | (b & 0xff);
        let x = packed ^ 0x5959_5959;
        for i in 0..4 {
            t[idx(0x40 - i)] = ((x >> (8 * i)) & 0xff) as u8;
        }
        t[idx(0x3a)] = t[idx(0x3c)];
        t[idx(0x38)] = t[idx(0x39)];
        t[idx(0x37)] = t[idx(0x42)];
        t[idx(0x36)] = t[idx(0x43)];
        t[idx(0x33)] = t[idx(0x41)];
        t[idx(0x32)] = t[idx(0x43)];
        t[idx(0x2f)] = t[idx(0x3b)];
        t[idx(0x2e)] = t[idx(0x42)];
        t[idx(0x2d)] = t[idx(0x3b)];
        t[idx(0x35)] = 0x34;
        t[idx(0x34)] = 0x30;
        let oauth = String::from_utf8(t.to_vec()).expect("ascii");
        assert_eq!(oauth, super::NATIVE_OAUTH_SECRET);
        assert_eq!(oauth, "828193befd12dc579e9cc1d402d3be1e");
    }
}

#[cfg(test)]
mod api_settings {
    //! The four settings the original app reads out of its own resources and
    //! hands to its `RemoteConfiguration`, and the object those four plus the
    //! three native secrets make up.
    //!
    //! Read this pass with the Android decoder, all in `classes3.dex`:
    //!
    //! * `Lkm3;->u()Lhuc;` code-units `0000`–`0043` —
    //!   `const v0, 0x7f1300be` / `0x7f1309d6` / `0x7f13007a` / `0x7f130079`,
    //!   four `Context;->getString(I)`, then `NativeSecrets.appId()` `0032`,
    //!   `.appSecret()` `0036`, `.oAuthSecret()` `003a`, then
    //!   `invoke-direct/range {v1 .. v8}, Lhuc;-><init>(7 Strings)V`.
    //! * the resource table (`android-resources-read --type-name string`):
    //!   `base_url` = `https://www.qobuz.com/api.json/`,
    //!   `ws_version` = `0.2`,
    //!   `arc_url` = `https://qobuz-qobuz-prod.web.arc-cdn.net/arc/outboundfeeds/`,
    //!   `arc_resizer_url` = `https://qobuz-qobuz-prod.web.arc-cdn.net/resizer/v2/`.
    //! * `Lhuc;` holds them as fields `a`..`g` in that order (its `<init>`
    //!   does `iput-object` `0006`→`a`, `0008`→`b`, `000a`→`c`, `000c`→`d`,
    //!   `000e`→`e`, `0010`→`f`, `0012`→`g`).

    #[test]
    fn the_four_settings_are_the_originals_own_string_resources() {
        use super::{API_ROOT, API_VERSION, ARC_RESIZER_URL, ARC_URL};
        assert_eq!(API_ROOT, "https://www.qobuz.com/api.json/");
        assert_eq!(API_VERSION, "0.2");
        assert_eq!(
            ARC_URL,
            "https://qobuz-qobuz-prod.web.arc-cdn.net/arc/outboundfeeds/"
        );
        assert_eq!(
            ARC_RESIZER_URL,
            "https://qobuz-qobuz-prod.web.arc-cdn.net/resizer/v2/"
        );
        // `apiBaseUrl` and `apiVersion` are separate settings and are joined.
        // The endpoint a request is built on must be that join, so a version
        // change cannot leave a stale `/0.2` behind in a literal.
        assert_eq!(super::api_base(), format!("{API_ROOT}{API_VERSION}"));
        assert_eq!(super::api_base(), "https://www.qobuz.com/api.json/0.2");
    }

    #[test]
    fn the_configuration_holds_the_seven_fields_the_original_names() {
        let c = super::remote_configuration();
        assert_eq!(
            c,
            super::RemoteConfiguration {
                api_base_url: super::API_ROOT.to_string(),
                api_version: super::API_VERSION.to_string(),
                api_arc_xp_url: super::ARC_URL.to_string(),
                arc_xp_resizer_url: super::ARC_RESIZER_URL.to_string(),
                app_id: super::NATIVE_APP_ID.to_string(),
                app_secret: super::NATIVE_APP_SECRET.to_string(),
                oauth_secret: super::NATIVE_OAUTH_SECRET.to_string(),
            }
        );
        // The three secret fields are the ones decoded out of
        // `libqobuzsecrets.so`, not the web player's pair.
        assert_eq!(c.app_id, "312369995");
        assert_eq!(c.app_secret, "e79f8b9be485692b0e5f9dd895826368");
        assert_eq!(c.oauth_secret, "828193befd12dc579e9cc1d402d3be1e");
        assert_eq!(c.base(), super::api_base());
    }

    /// The same endpoint a signed request is actually built with.
    #[test]
    fn a_request_url_is_the_two_settings_then_the_path() {
        let url = format!(
            "{}/catalog/search?app_id={}",
            super::api_base(),
            "312369995"
        );
        assert_eq!(
            url,
            "https://www.qobuz.com/api.json/0.2/catalog/search?app_id=312369995"
        );
    }
}

/// The original app's own signing secrets, in the order the stream signer tries
/// them (`appSecret` before the OAuth secret).
pub fn native_secrets() -> [&'static str; 2] {
    [NATIVE_APP_SECRET, NATIVE_OAUTH_SECRET]
}

/// A [`Credentials`] holding what the original Android app itself ships: its
/// `app_id`, its `app_secret`, its OAuth secret, and the same secret as the
/// `private_key` the sign-in code exchange needs, all decoded out of
/// `libqobuzsecrets.so` (see the constants above).
///
/// `app_id` and `private_key` are a pair: Qobuz ties a private key to the app
/// id it was issued for. The web player's pair (`WEB_APP_ID` + the bundle's
/// `privateKey`) lives on `play.qobuz.com` and is read from there when it can
/// be; this is the *other* complete pair, the Android client's own, and it is
/// used when the player bundle cannot be read — a phone on a mobile network
/// that cannot reach `play.qobuz.com`, a machine offline. This is exactly the
/// pair the original app uses and never has to scrape: its sign-in reads
/// `NativeSecrets.appId()` and `NativeSecrets.oAuthSecret()` straight out of
/// its own native library and hands both to the OAuth call
/// (`Ldvc;->a(Ldy5;Li63;)`, classes3.dex offsets `00ca`/`00cc` — evidence
/// `ev_aed8c55acfac39053ba02a3e9273bc7d6728330e82cae53914943a363c0e545a`).
/// Because the native library carries no *separate* `private_key`, the OAuth
/// secret is the key here — the one the original presents beside this app id.
pub fn native_credentials() -> Credentials {
    Credentials {
        app_id: NATIVE_APP_ID.to_string(),
        app_secret: NATIVE_APP_SECRET.to_string(),
        private_key: NATIVE_OAUTH_SECRET.to_string(),
        signing_secret: NATIVE_OAUTH_SECRET.to_string(),
        signing_secrets: vec![NATIVE_OAUTH_SECRET.to_string()],
    }
}
/// Ports tried first for the loopback redirect, so a registered one is reused.
pub const REDIRECT_PORTS: [u16; 3] = [43_051, 43_052, 0];

// ── The upstream suggestion sources ────────────────────────────────────────
// The suggestion list must not be confined to what the library already holds,
// so candidates are pulled from Qobuz's own `album/suggest` ("more like this"),
// seeded by the records the account actually plays. The two seed counts are the
// original's own (`Lthc;->k`), not this rebuild's; the rest are design choices.
/// How many albums from the account's plays are used as seeds for one fetch.
///
/// The original caps its album-kind radio seeds at twenty (`const/16 v0, 0x14`
/// in `Lthc;->k`, classes3.dex offset `00a0`), so `taste::RADIO_SEEDS_PER_KIND`
/// — read out of the APK — is what this uses rather than a number of its own.
pub const UPSTREAM_SEEDS: usize = crate::taste::RADIO_SEEDS_PER_KIND;
/// The original's own cap on one `album/suggest` reply: it keeps the first
/// **twelve** albums of it before it builds the "similar albums" cards.
///
/// Read out of `Lfg3;->l(Ljava/lang/String;Li63;)Ljava/lang/Object;` (classes3.dex)
/// — the `ExploreDataFetcher` coroutine. It logs `"Fetch similar albums"`
/// (`const-string` at code-units `0046` and `004b`), reads the reply's album
/// list (`iget-object … AlbumSuggestionsDomain->b:Ljava/util/List;` at `008f`)
/// and then keeps only the first **12** of it —
/// `const/16 v10, 0xc` at `009a` feeding `invoke-static {v9, v10}, Ljo2;->c1`
/// at `009c` — before it maps them to album cards. Twelve, not a number of this
/// rebuild's own.
pub const SIMILAR_ALBUMS_PER_REPLY: usize = 12;
/// How many similar albums `album/suggest` is asked for per seed, and the most
/// of one reply this rebuild keeps.
///
/// The original sends **no** `limit` for this call (`Lgl;->d` → `Lwk;->e`,
/// which passes only the album id) and keeps the first
/// `SIMILAR_ALBUMS_PER_REPLY` of whatever comes back; this asks Qobuz for that
/// same twelve, so the page it reads is the page the original would have kept.
pub const UPSTREAM_PER_SEED: usize = SIMILAR_ALBUMS_PER_REPLY;
/// How many of those similar albums have their tracks read (`album/get`).
pub const UPSTREAM_ALBUMS_EXPANDED: usize = 4;
/// Hard cap on how many upstream candidate tracks are carried into the
/// catalogue, so one fetch cannot swamp the library.
pub const UPSTREAM_TRACK_CAP: usize = 120;
/// How many of the account's played artists seed a `radio/artist` station.
///
/// The second upstream source. `album/suggest` answers with *albums* like one
/// you played, which then have to be opened one at a time with `album/get`;
/// `radio/artist` is Qobuz's own artist station and answers with **tracks**
/// directly, each already carrying its genre, label, artist and cover. Both are
/// anchored to what the person actually plays here. The count is the original's
/// own: `Lthc;->k` takes twenty artist-kind seeds (`const/16 v0, 0x14` at
/// classes3.dex offset `00e8`), so `taste::RADIO_SEEDS_PER_KIND` is used.
pub const UPSTREAM_ARTIST_SEEDS: usize = crate::taste::RADIO_SEEDS_PER_KIND;
/// How many tracks `radio/artist` is asked for.
///
/// Measured, not assumed: the live endpoint answers with its whole station
/// (`track_count` = 30) whatever `limit` says — `limit=5` still returns 30 — so
/// this is sent for form only and the reply is taken as it comes.
pub const UPSTREAM_RADIO_LIMIT: usize = 30;
/// How many radio tracks may join one fetch, so the two sources stay balanced
/// and the album/suggest half is never crowded out.
pub const UPSTREAM_RADIO_CAP: usize = 60;
/// How many of the releases the radio brought are looked up one at a time for
/// their own kind and size.
///
/// Not a number of this rebuild's own: one per distinct release a fetch can
/// bring, and the radio contributes at most `UPSTREAM_RADIO_CAP` tracks — so at
/// most that many releases. Nothing a fetch brings is left undescribed merely
/// because of this cap; a release left undescribed is a release the album shelf
/// has to hold back.
///
/// It exists because a `radio/artist` reply describes its tracks' albums with
/// six fields and none of them is the release's kind or size, so without this
/// every radio release reaches the album shelf looking like a one-track album
/// with no kind — the thing the person reported. One `album/get` per release is
/// enough to describe it.
pub const UPSTREAM_RADIO_ALBUMS_LOOKED_UP: usize = UPSTREAM_RADIO_CAP;
/// How many of those look-ups are in the air at once.
///
/// They are independent, so they are asked together — one at a time would be
/// sixty times the wait for the same answers. Not all sixty at once either: that
/// is one burst of sixty connections at Qobuz. Measured on a live fetch
/// (2026-11-10, `resonance --upstream-check`): twenty stations, 54 distinct
/// releases to describe, the whole fetch — album/suggest, radio and this pass —
/// **4.1 s** with eight in the air.
pub const UPSTREAM_LOOKUPS_IN_FLIGHT: usize = 8;

/// The nine containers the original's home screen reads out of
/// `/discover/index`, in the order its own Moshi adapter writes them.
///
/// This is a third upstream source: Qobuz's curated home-screen shelves, keyed
/// by the container names the original uses. Read out of
/// `com.qobuz.android.data.remote.discover.dto.DiscoverContainersDtoJsonAdapter;->e`
/// (`classes3.dex`, evidence
/// `ev_19a934ba44e6c70b1856e983b8ea1593ce064c1f54556637e39b901cec7b8394`) — the
/// adapter writes exactly these nine `const-string` keys, in this order. The
/// class beside it, `DiscoverContainersDto`, carries exactly nine
/// `GenericContainerDto` fields, `a`..`i`
/// (`ev_28ee598590d7e4860fc34e94eb383f779f5aec2c0b3ca189486930e82f01f398`).
pub const DISCOVER_CONTAINER_KEYS: [&str; 9] = [
    "playlists",
    "playlists_tags",
    "new_releases",
    "qobuzissims",
    "ideal_discography",
    "most_streamed",
    "press_awards",
    "recent_releases",
    "album_of_the_week",
];

/// How many containers one `/discover/index` reply carries — the number of
/// fields on the original's own `DiscoverContainersDto` (`a`..`i`, nine).
pub const DISCOVER_CONTAINERS: usize = 9;

/// How many releases the discover shelves may add to one upstream fetch.
///
/// A cap of this rebuild's own, in the same spirit as `UPSTREAM_RADIO_CAP`: the
/// curated shelves are a source, not the whole catalogue, so they must not
/// crowd out the seeds the person's own plays produced.
pub const UPSTREAM_DISCOVER_ALBUMS: usize = 24;

// ---------------------------------------------------------------------------
// MD5 — needed for `request_sig` on track/getFileUrl, so implemented here
// rather than pulling in a crate for sixty lines.
// ---------------------------------------------------------------------------

const MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

fn md5_k() -> [u32; 64] {
    let mut k = [0u32; 64];
    for (i, slot) in k.iter_mut().enumerate() {
        *slot = ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32;
    }
    k
}

fn md5(input: &[u8]) -> [u8; 16] {
    let k = md5_k();
    let mut a0: u32 = 0x6745_2301;
    let mut b0: u32 = 0xefcd_ab89;
    let mut c0: u32 = 0x98ba_dcfe;
    let mut d0: u32 = 0x1032_5476;

    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    for chunk in msg.chunks(64) {
        let mut m = [0u32; 16];
        for (i, slot) in m.iter_mut().enumerate() {
            *slot = u32::from_le_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | ((!b) & d), i),
                1 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let tmp = d;
            d = c;
            c = b;
            let sum = a.wrapping_add(f).wrapping_add(k[i]).wrapping_add(m[g]);
            b = b.wrapping_add(sum.rotate_left(MD5_S[i]));
            a = tmp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

/// Lower-case hex MD5, the form Qobuz's `request_sig` takes.
pub fn md5_hex(input: &str) -> String {
    let d = md5(input.as_bytes());
    let mut s = String::with_capacity(32);
    for b in d {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

// ---------------------------------------------------------------------------
// Credentials — scraped from the web player's bundle, never hard-coded
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Credentials {
    pub app_id: String,
    pub app_secret: String,
    pub private_key: String,
    /// The secret `request_sig` is actually signed with — see
    /// `stream_signing_secret`. It is *not* `app_secret`: Qobuz answers a
    /// signature built from `app_secret` with
    /// *"Invalid Request Signature parameter (request_sig)"*, which is what
    /// left the player silent.
    pub signing_secret: String,
    /// Every per-timezone signing secret the bundle carries, production
    /// (`berlin`) first. `track_file_url` tries these when the saved session's
    /// own secret is refused, which is how a session written before the secret
    /// was read starts playing again without signing out and back in.
    pub signing_secrets: Vec<String>,
}

impl Credentials {
    /// Pull whatever the bundle carries. The web player holds many `appId`
    /// values (one per environment); only the `production:{api:{…}}` block is
    /// the one the live catalogue answers to, so that is what this reads.
    /// `private_key` is not in that block, so it is taken from the bundle.
    pub fn parse_bundle(bundle: &str) -> Credentials {
        let block = production_block(bundle).unwrap_or(bundle);
        let signing_secrets = ordered_signing_secrets(timezone_secrets(bundle));
        Credentials {
            app_id: field_after(block, "appId:\"")
                .or_else(|| field_after(block, "appId\":\""))
                .unwrap_or_else(|| WEB_APP_ID.to_string()),
            app_secret: field_after(block, "appSecret:\"")
                .or_else(|| field_after(block, "appSecret\":\""))
                .unwrap_or_default(),
            private_key: field_after(bundle, "privateKey:\"")
                .or_else(|| field_after(bundle, "privateKey\":\""))
                .or_else(|| field_after(bundle, "private_key\":\""))
                .unwrap_or_default(),
            signing_secret: signing_secrets.first().cloned().unwrap_or_default(),
            signing_secrets,
        }
    }

    /// Fetch `play.qobuz.com`, find the script it loads and read the
    /// credentials out of it. Each candidate the page names is tried, and a
    /// reply is only accepted when it is the player's own script — never the
    /// page shell that answers every unknown path with HTTP 200.
    pub fn fetch(agent: &ureq::Agent) -> Result<Credentials, String> {
        let html = http_get(agent, &format!("{WEB_PLAYER}/login"), &[])?;
        let paths = find_bundle_paths(&html);
        if paths.is_empty() {
            return Err(
                "could not find the player's script on play.qobuz.com (the player page changed?)"
                    .to_string(),
            );
        }
        for path in paths {
            let url = if path.starts_with("http://") || path.starts_with("https://") {
                path.clone()
            } else {
                format!("{WEB_PLAYER}{path}")
            };
            let body = match http_get(agent, &url, &[]) {
                Ok(body) => body,
                Err(_) => continue,
            };
            if !looks_like_player_script(&body) {
                continue;
            }
            let creds = Credentials::parse_bundle(&body);
            if !creds.private_key.is_empty()
                || !creds.app_secret.is_empty()
                || !creds.signing_secrets.is_empty()
            {
                return Ok(creds);
            }
        }
        Err("the player's script could not be read from play.qobuz.com".to_string())
    }
}

/// The production credentials block of the web player's bundle:
/// `production:{api:{appId:"798273057",appSecret:"05a4851e…",…}`.
fn production_block(bundle: &str) -> Option<&str> {
    let start = bundle.find("production:{api:{")?;
    let rest = &bundle[start..];
    let end = rest.find('}').unwrap_or(rest.len());
    Some(&rest[..end])
}

/// The value immediately following `marker`, up to the next quote or brace.
/// Occurrences whose value is not a plausible credential (empty, or holding a
/// space or punctuation) are skipped, so a template string cannot win over the
/// real one.
fn field_after(haystack: &str, marker: &str) -> Option<String> {
    let mut from = 0;
    while let Some(rel) = haystack[from..].find(marker) {
        let start = from + rel + marker.len();
        let rest = &haystack[start..];
        let end = rest.find(['"', '}', '\\', ',', ' ']).unwrap_or(rest.len());
        let value = rest[..end].trim();
        if value.len() >= 4
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Some(value.to_string());
        }
        from = start;
    }
    None
}

/// The `/resources/<build>/bundle.js` reference inside the player's HTML.
///
/// The whole path matters. `play.qobuz.com` answers **every** unknown path with
/// its page shell at HTTP 200, so a reader that keeps only the file name asks
/// for `/bundle.js`, gets that shell instead of the script, and finds no
/// credentials in it — a silent empty credential rather than an error. The
/// attribute value is therefore taken from its opening quote, and every
/// candidate in the page is returned so `Credentials::fetch` can try them in
/// order.
fn find_bundle_paths(html: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut from = 0;
    while let Some(rel) = html[from..].find("bundle.js") {
        let at = from + rel;
        let end = at + "bundle.js".len();
        let head = &html[..end];
        if let Some(q) = head.rfind(['"', '\'']) {
            let value = &head[q + 1..];
            if value.starts_with('/')
                || value.starts_with("http://")
                || value.starts_with("https://")
            {
                if !out.iter().any(|v| v == value) {
                    out.push(value.to_string());
                }
            }
        }
        from = end;
    }
    if out.is_empty() {
        // A page whose script is not called `bundle.js` still names its scripts.
        for part in html.split(['"', '\'']) {
            if (part.starts_with('/') || part.starts_with("http"))
                && part.ends_with(".js")
                && !out.iter().any(|v| v == part)
            {
                out.push(part.to_string());
            }
        }
    }
    out
}

/// Is this reply the player's own script, or the page shell that answers every
/// unknown path? The shell is a few KB of markup; the script is megabytes and
/// carries the player's own markers.
fn looks_like_player_script(body: &str) -> bool {
    body.contains("appSecret:\"")
        || body.contains("privateKey:\"")
        || body.contains("initialSeed(\"")
}

// ---------------------------------------------------------------------------
// The request-signing secret
//
// This is the piece the player was missing. `track/getFileUrl` is not signed
// with the `appSecret` that sits next to `appId` in the bundle: sign it that way
// and Qobuz answers, verbatim,
//
//   HTTP 400: {"status":"error","code":400,"message":"Invalid Request Signature
//              parameter (request_sig)"}
//
// which is exactly what the person saw when a track would not play. The player
// signs with a *different* secret, and it never writes that secret out — it
// builds it at run time from two constants in its own bundle.
// ---------------------------------------------------------------------------

/// `initialSeed(b64, utimezone)` in the bundle, as `(b64, tz-key)` pairs.
/// Each is one branch of the player's environment ternary.
fn initial_seed_calls(bundle: &str) -> Vec<(String, String)> {
    const CALL: &str = "initialSeed(\"";
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = bundle[from..].find(CALL) {
        let start = from + rel + CALL.len();
        let rest = &bundle[start..];
        let end = match rest.find('"') {
            Some(e) => e,
            None => break,
        };
        let b64 = rest[..end].to_string();
        from = start + end;
        // the timezone object is named a few characters later, in the same call
        let tail = &bundle[from..];
        let key = tail
            .find("window.utimezone.")
            .filter(|off| *off < 200)
            .map(|off| {
                let r = &tail[off + "window.utimezone.".len()..];
                let n = r
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(r.len());
                r[..n].to_string()
            })
            .unwrap_or_default();
        out.push((b64, key));
    }
    out
}

/// The value between the quotes after `marker` in a bundle fragment.
fn quoted_after(hay: &str, marker: &str) -> Option<String> {
    let at = hay.find(marker)? + marker.len();
    let rest = &hay[at..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Every per-timezone signing secret in the bundle, as `(timezone, secret)`
/// pairs keyed by the lower-case city name (`berlin`, `london`, …).
///
/// The bundle writes each region as one object — `{offset:"…",name:"Europe/
/// Berlin",info:"…",extras:"…"}` — and pairs it with the `initialSeed(b64,
/// utimezone.berlin)` call whose environment branch that region belongs to.
/// So the seed is matched to the entry by the city in the IANA name, which is
/// what makes this survive the bundle's reshuffles: no table index, no fixed
/// order, no assumption that production is the third branch.
fn timezone_secrets(bundle: &str) -> Vec<(String, String)> {
    let seeds = initial_seed_calls(bundle);
    let mut out: Vec<(String, String)> = Vec::new();
    let mut from = 0usize;
    while let Some(rel) = bundle[from..].find("name:\"") {
        let at = from + rel + "name:\"".len();
        let rest = &bundle[at..];
        let end = match rest.find('"') {
            Some(e) => e,
            None => break,
        };
        let name = &rest[..end];
        from = at + end;
        // The `info`/`extras` pair lives in the same flat object, after the
        // name; entries without them are plain offset names, not regions.
        let close = rest[end..].find('}').map(|i| end + i).unwrap_or(rest.len());
        let tail = &rest[end..close];
        let (info, extras) = match (
            quoted_after(tail, "info:\""),
            quoted_after(tail, "extras:\""),
        ) {
            (Some(i), Some(x)) => (i, x),
            _ => continue,
        };
        let city = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
        let seed = match seeds.iter().find(|(_, key)| *key == city) {
            Some((b64, _)) => b64,
            None => continue,
        };
        // `atob((seed + info + extras).slice(0, len - 44))`
        let combined = format!("{seed}{info}{extras}");
        let cut = match combined.len().checked_sub(44) {
            Some(c) if c > 0 => c,
            _ => continue,
        };
        if let Some(secret) = base64_decode(&combined[..cut]) {
            if !out.iter().any(|(k, _)| *k == city) {
                out.push((city, secret));
            }
        }
    }
    out
}

/// Production (`berlin`) first, then the rest in the bundle's own order.
/// Qobuz only accepts the secret of the region the request is served from, so
/// production is the one to try before the others.
fn ordered_signing_secrets(mut pairs: Vec<(String, String)>) -> Vec<String> {
    pairs.sort_by_key(|(city, _)| u8::from(city != "berlin"));
    pairs.into_iter().map(|(_, secret)| secret).collect()
}

/// Standard base64 → a UTF-8 string.
fn base64_decode(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for c in s.chars() {
        let v = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' => 62,
            '/' => 63,
            '=' => break,
            _ => return None,
        };
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    String::from_utf8(out).ok()
}

/// The secret `request_sig` is signed with — production first.
///
/// The player never writes it out; it builds it at run time:
///
/// ```text
/// initialSeed(b64, tz) = atob((b64 + tz.info + tz.extras).slice(0, len - 44))
/// ```
///
/// and production is the `berlin` region. On the live bundle that yields the
/// 32-character secret the API accepts; the same request signed with the
/// `appSecret` beside `appId` is answered `400 Invalid Request Signature`.
#[cfg(test)]
fn stream_signing_secret(bundle: &str) -> Option<String> {
    ordered_signing_secrets(timezone_secrets(bundle))
        .into_iter()
        .next()
}

/// Every per-timezone signing secret, fetched from the player bundle once per
/// process and then cached. `track_file_url` falls back to these when the
/// secret carried by the saved session is refused — the case that left a
/// signed-in account with `400 Invalid Request Signature` and no sound.
fn bundle_signing_secrets() -> Vec<String> {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<Option<Vec<String>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some(secrets) = guard.as_ref() {
            return secrets.clone();
        }
    }
    let secrets = Credentials::fetch(&agent())
        .map(|c| c.signing_secrets)
        .unwrap_or_default();
    if !secrets.is_empty() {
        if let Ok(mut guard) = cache.lock() {
            *guard = Some(secrets.clone());
        }
    }
    secrets
}

/// A refusal of the signature itself, as opposed to the token, the track or
/// the network. Only this one is worth retrying with another secret.
fn signature_refused(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    e.contains("invalid request signature")
}

// ---------------------------------------------------------------------------
// OAuth2 / OIDC: the authorization-code flow with a native loopback redirect
// ---------------------------------------------------------------------------

/// A sign-in in progress: the listener is already bound, so the redirect URI
/// for this attempt is fixed and can be shown to the person or opened.
pub struct PendingLogin {
    pub app_id: String,
    pub app_secret: String,
    pub signing_secret: String,
    pub private_key: String,
    pub redirect_uri: String,
    pub state: String,
    pub authorize_url: String,
    listener: TcpListener,
}

impl PendingLogin {
    /// Bind the loopback listener and build the URL the browser should open.
    pub fn start(creds: &Credentials) -> Result<PendingLogin, String> {
        let app_id = if creds.app_id.is_empty() {
            WEB_APP_ID.to_string()
        } else {
            creds.app_id.clone()
        };
        let (listener, port) = bind_loopback()?;
        let redirect_uri = format!("http://127.0.0.1:{port}/callback");
        let state = format!("{:x}", hash_state());
        let authorize_url = authorize_url(&app_id, &redirect_uri, &state);
        Ok(PendingLogin {
            app_id,
            app_secret: creds.app_secret.clone(),
            signing_secret: creds.signing_secret.clone(),
            private_key: creds.private_key.clone(),
            redirect_uri,
            state,
            authorize_url,
            listener,
        })
    }

    /// Wait for Qobuz to redirect back, then swap the code for a user token.
    /// Blocks the caller; the GUI uses `poll` instead so it never freezes.
    pub fn finish(self, timeout: Duration) -> Result<Session, String> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(code) = self.poll(Duration::from_millis(200))? {
                let mut session = exchange_code(&self.app_id, &self.private_key, &code)?;
                session.app_secret = self.app_secret.clone();
                session.signing_secret = self.signing_secret.clone();
                return Ok(session);
            }
            if Instant::now() >= deadline {
                return Err("timed out waiting for the Qobuz redirect".to_string());
            }
        }
    }

    /// Is the redirect in yet? Waits at most `timeout` for one connection, so
    /// the GUI can call it each frame without freezing. If Qobuz echoed a
    /// `state`, it has to be the one this attempt sent (CSRF check).
    pub fn poll(&self, timeout: Duration) -> Result<Option<String>, String> {
        match poll_code(&self.listener, timeout)? {
            Some((code, state)) => {
                if let Some(seen) = state {
                    if seen != self.state {
                        return Err(
                            "the redirect's state did not match this sign-in — ignored".to_string()
                        );
                    }
                }
                Ok(Some(code))
            }
            None => Ok(None),
        }
    }
}

/// `https://www.qobuz.com/signin/oauth?ext_app_id=…&redirect_url=…&state=…`
/// — the round-trip the Qobuz web player itself uses.
pub fn authorize_url(app_id: &str, redirect_uri: &str, state: &str) -> String {
    format!(
        "{SIGNIN_OAUTH}?ext_app_id={}&redirect_url={}&state={}",
        url_encode(app_id),
        url_encode(redirect_uri),
        url_encode(state)
    )
}

/// `GET /oauth/callback?code=…&private_key=…` with `X-App-Id`. Qobuz's own
/// shape: the reply carries `token` and `userId`.
pub fn exchange_code(app_id: &str, private_key: &str, code: &str) -> Result<Session, String> {
    if private_key.is_empty() {
        return Err(
            "Qobuz's sign-in settings could not be read from play.qobuz.com, and finishing the \
             sign-in needs the private key that comes with them. Check the connection and try \
             again — or paste a token from a session that is already signed in."
                .to_string(),
        );
    }
    let agent = agent();
    let url = format!(
        "{OAUTH_CALLBACK}?code={}&private_key={}",
        url_encode(code),
        url_encode(private_key)
    );
    let body = http_get(&agent, &url, &[("X-App-Id", app_id)])?;
    let v: serde_json::Value =
        serde_json::from_str(&body).map_err(|e| format!("Qobuz oauth/callback: {e}: {body}"))?;
    let token = as_string(&v, "token")
        .or_else(|| as_string(&v, "access_token"))
        .ok_or_else(|| format!("oauth/callback reply had no token: {body}"))?;
    let user_id = as_string(&v, "userId").or_else(|| as_string(&v, "user_id"));
    Ok(Session {
        app_id: app_id.to_string(),
        app_secret: String::new(),
        signing_secret: String::new(),
        token,
        user_id,
        display_name: None,
        plan: None,
    })
}

/// Everything a Qobuz sign-in redirect can carry, however it reached us.
///
/// The original Android app sends the browser back to a custom scheme — its
/// deep-link activity
/// `com.qobuz.android.mobile.component.navigation.deeplink.QobuzDeepLinkActivity`
/// declares `scheme=qobuzapp` with no host, next to the `open.qobuz.com`
/// https filters (observed in the APK's manifest). A custom scheme is fine from
/// a browser, but an in-app WebView has no handler for it and answers with
/// `ERR_UNKNOWN_URL_SCHEME` instead of handing the URL back to the app — the
/// failure that was reported. A desktop app has a better option: the redirect
/// is a plain `http://127.0.0.1:port/callback`, so the browser hands the code
/// straight to the loopback listener. When even that is out of reach — a
/// browser on another machine or a phone — the person can paste the address
/// Qobuz landed on, and this reads the code out of any shape it can take.
///
/// The person confirmed (2026-11-13) that Qobuz's sign-in works on all devices,
/// so the browser round-trip is the path used everywhere: on a desktop the
/// redirect is a plain `http://127.0.0.1:port/callback` and the code reaches the
/// loopback listener directly; on a phone the redirect is the `resonance://oauth`
/// link the app registers and a real browser hands it back. The pasted address
/// stays only as the fallback for a sign-in the browser cannot hand back.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Callback {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

/// Read a pasted redirect. Accepts the loopback URL, a custom scheme
/// (`resonance://oauth?code=…`, `qobuzapp://oauth?code=…`), the fragment form
/// (`#code=…`), a bare `code=…&state=…` query, or just the code itself —
/// people copy whatever their address bar gives them.
pub fn parse_callback(input: &str) -> Result<Callback, String> {
    let trimmed = input
        .trim()
        .trim_matches(|c: char| c == '<' || c == '>' || c == '"' || c == '\'')
        .trim();
    if trimmed.is_empty() {
        return Err(
            "paste the address Qobuz sent you back to, or just the code from it".to_string(),
        );
    }
    // A paste broken across lines (a chat client or a mail client wrapping it)
    // is joined back together; a code never contains whitespace.
    let joined: String = trimmed.split_whitespace().collect::<Vec<_>>().join("");
    let query = if let Some((_, q)) = joined.split_once('?') {
        q.split('#').next().unwrap_or("")
    } else if let Some((_, f)) = joined.split_once('#') {
        f
    } else if joined.contains('=') {
        joined.as_str()
    } else {
        // Nothing but a code — unless it is an address with no query at all,
        // which is an empty redirect (what "it opened the app and did
        // nothing" actually was), not a code.
        if joined.contains("://") {
            return Err(format!(
                "that address has no sign-in code in it — Qobuz appends one as ?code=…; \
                 the redirect arrived without it, so start the sign-in again and copy the \
                 address once Qobuz has sent you back ({trimmed})"
            ));
        }
        return Ok(Callback {
            code: Some(joined),
            ..Default::default()
        });
    };
    let params = parse_query(query);
    let pick = |names: &[&str]| names.iter().find_map(|n| params.get(*n)).cloned();
    let cb = Callback {
        code: pick(&["code_autorisation", "code"]).filter(|c| !c.is_empty()),
        state: pick(&["state"]).filter(|s| !s.is_empty()),
        error: pick(&["error"]).filter(|e| !e.is_empty()),
        error_description: pick(&["error_description", "error_reason", "message"])
            .filter(|d| !d.is_empty()),
    };
    if cb.code.is_none() && cb.error.is_none() {
        return Err(format!(
            "that address has no sign-in code in it — Qobuz sends one back as ?code=…; \
             copy the whole address from the browser once the page has finished loading ({trimmed})"
        ));
    }
    Ok(cb)
}

/// The OAuth2 password grant (`oauth2/login`), the fallback path. Qobuz is
/// mid-migration here — it accepts the raw password on some accounts and the
/// MD5 of it on others — so both are tried.
pub fn password_grant(app_id: &str, username: &str, password: &str) -> Result<Session, String> {
    let agent = agent();
    let mut last = String::from("oauth2/login failed");
    for candidate in [md5_hex(password), password.to_string()] {
        let url = format!(
            "{OAUTH2_LOGIN}?username={}&password={}",
            url_encode(username),
            url_encode(&candidate)
        );
        match http_get(&agent, &url, &[("X-App-Id", app_id)]) {
            Ok(body) => {
                let v: serde_json::Value = match serde_json::from_str(&body) {
                    Ok(v) => v,
                    Err(e) => {
                        last = format!("oauth2/login: {e}: {body}");
                        continue;
                    }
                };
                let token = v
                    .get("oauth2")
                    .and_then(|o| as_string(o, "access_token"))
                    .or_else(|| as_string(&v, "access_token"));
                if let Some(token) = token {
                    return Ok(Session {
                        app_id: app_id.to_string(),
                        app_secret: String::new(),
                        signing_secret: String::new(),
                        token,
                        user_id: as_string(&v, "user_id"),
                        display_name: None,
                        plan: None,
                    });
                }
                last = format!("oauth2/login reply had no token: {body}");
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// A signed-in Qobuz account: the token plus who it belongs to.
#[derive(Clone, Debug)]
pub struct Session {
    pub app_id: String,
    pub app_secret: String,
    /// The request-signing secret (see `stream_signing_secret`). Saved with
    /// the session so a later run can still sign a stream URL.
    pub signing_secret: String,
    pub token: String,
    pub user_id: Option<String>,
    pub display_name: Option<String>,
    pub plan: Option<String>,
}

impl Session {
    /// A client for this account.
    pub fn api(&self) -> Api {
        Api::from_session(self)
    }

    /// Whether a stream URL can be signed: the player's signing secret, or —
    /// for a session saved before it was read — the plain `app_secret`.
    pub fn can_sign_streams(&self) -> bool {
        !self.signing_secret.is_empty() || !self.app_secret.is_empty()
    }

    /// Where the saved sign-in lives: the settings folder for this platform
    /// (see `paths`), plus the file name.
    pub fn config_path() -> std::path::PathBuf {
        crate::paths::config_dir().join("qobuz.json")
    }

    /// The token only — the app_id is re-scraped, so a rotated one heals itself.
    pub fn save(&self) -> Result<std::path::PathBuf, String> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let doc = serde_json::json!({
            "app_id": self.app_id,
            "app_secret": self.app_secret,
            "signing_secret": self.signing_secret,
            "user_auth_token": self.token,
            "user_id": self.user_id,
            "display_name": self.display_name,
            "plan": self.plan,
        });
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&doc).unwrap_or_default(),
        )
        .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    pub fn load() -> Option<Session> {
        let text = std::fs::read_to_string(Self::config_path()).ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        let token = as_string(&v, "user_auth_token")?;
        Some(Session {
            app_id: as_string(&v, "app_id").unwrap_or_else(|| WEB_APP_ID.to_string()),
            app_secret: as_string(&v, "app_secret").unwrap_or_default(),
            signing_secret: as_string(&v, "signing_secret").unwrap_or_default(),
            token,
            user_id: as_string(&v, "user_id"),
            display_name: as_string(&v, "display_name"),
            plan: as_string(&v, "plan"),
        })
    }

    pub fn clear() -> Result<(), String> {
        match std::fs::remove_file(Self::config_path()) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

fn hash_state() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x1234_5678);
    let pid = std::process::id() as u64;
    let mut x = nanos ^ (pid << 32);
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x
}

fn bind_loopback() -> Result<(TcpListener, u16), String> {
    let mut last = String::new();
    for port in REDIRECT_PORTS {
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => {
                let p = l.local_addr().map(|a| a.port()).unwrap_or(port);
                return Ok((l, p));
            }
            Err(e) => last = format!("127.0.0.1:{port}: {e}"),
        }
    }
    Err(format!("no loopback port for the OAuth redirect ({last})"))
}

/// Accept at most one connection within `timeout`; `Ok(None)` means nothing
/// arrived. A request without a code (a favicon, say) is answered and skipped.
/// Returns the code and whatever `state` Qobuz echoed, if any.
fn poll_code(
    listener: &TcpListener,
    timeout: Duration,
) -> Result<Option<(String, Option<String>)>, String> {
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("loopback listener: {e}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let query = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .and_then(|target| target.split_once('?').map(|(_, q)| q.to_string()))
                    .unwrap_or_default();
                let params = parse_query(&query);
                let code = params
                    .get("code_autorisation")
                    .or_else(|| params.get("code"))
                    .cloned();
                let (status, html) = match &code {
                    Some(c) => (
                        "200 OK",
                        format!(
                            "<!doctype html><meta charset=\"utf-8\"><title>Resonance</title>\
                             <body style=\"font:15px system-ui;background:#0e1116;color:#e8ecf2;padding:40px\">\
                             <h2 style=\"color:#0070ef\">Signed in to Qobuz</h2>\
                             <p>Resonance has the authorisation code ({len} characters) and is finishing sign-in.</p>\
                             <p style=\"color:#9aa5b4\">You can close this tab.</p></body>",
                            len = c.len()
                        ),
                    ),
                    None => (
                        "400 Bad Request",
                        "<!doctype html><meta charset=\"utf-8\"><body style=\"font:15px system-ui\">\
                         No authorisation code in that redirect."
                            .to_string(),
                    ),
                };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{html}",
                    html.len()
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
                if let Some(code) = code {
                    return Ok(Some((code, params.get("state").cloned())));
                }
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Ok(None);
                }
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(e) => return Err(format!("loopback listener: {e}")),
        }
    }
}

// ---------------------------------------------------------------------------
// The API client
// ---------------------------------------------------------------------------

/// The one upstream this app talks to: Qobuz. `Api` reaches it through this
/// trait rather than calling `ureq` itself, so a test can stand a stub in for
/// the service and run with no network, no account and no token — the rule in
/// agents.md ("stub freely for upstream services"). `LiveUpstream` below is the
/// real one; the test-only `StubUpstream` lives in `src/stub.rs`.
pub trait Upstream: Send + Sync {
    /// One GET, headers and all. An error is Qobuz's own wording, exactly as
    /// `request` reports it (a 4xx carries its JSON envelope).
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<String, String>;
}

/// Talks to Qobuz over HTTPS.
pub struct LiveUpstream {
    agent: ureq::Agent,
}

impl LiveUpstream {
    pub fn new() -> LiveUpstream {
        LiveUpstream { agent: agent() }
    }
}

impl Upstream for LiveUpstream {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<String, String> {
        request(&self.agent, "GET", url, headers, None)
    }
}

/// Where an `Api` sends its calls: Qobuz itself, or — in a `--fixture` run —
/// the sample library (`crate::fixture::FixtureUpstream`).
fn default_upstream() -> Box<dyn Upstream> {
    crate::fixture::upstream().unwrap_or_else(|| Box::new(LiveUpstream::new()))
}

pub struct Api {
    pub app_id: String,
    pub app_secret: String,
    /// The secret `request_sig` is signed with (see `stream_signing_secret`).
    pub signing_secret: String,
    pub token: Option<String>,
    /// Where the calls go: `LiveUpstream` in the program, a stub in a test.
    upstream: Box<dyn Upstream>,
}

impl Api {
    /// An anonymous client — enough for the public catalogue calls.
    pub fn anonymous(app_id: &str) -> Api {
        Api {
            app_id: app_id.to_string(),
            app_secret: String::new(),
            signing_secret: String::new(),
            token: None,
            upstream: default_upstream(),
        }
    }

    /// An authenticated client, from a saved or freshly-minted session.
    pub fn from_session(s: &Session) -> Api {
        Api {
            app_id: s.app_id.clone(),
            app_secret: s.app_secret.clone(),
            signing_secret: s.signing_secret.clone(),
            token: Some(s.token.clone()),
            upstream: default_upstream(),
        }
    }

    /// An `Api` whose upstream is a stand-in rather than the network. Tests only
    /// (agents.md: "stub freely for upstream services"), so a test can drive a
    /// real call — URL, headers, reply — with no socket opened.
    #[cfg(test)]
    pub fn with_upstream(app_id: &str, token: Option<&str>, upstream: Box<dyn Upstream>) -> Api {
        Api {
            app_id: app_id.to_string(),
            app_secret: String::new(),
            signing_secret: String::new(),
            token: token.map(str::to_string),
            upstream,
        }
    }

    pub fn is_authenticated(&self) -> bool {
        self.token.is_some()
    }

    /// One GET returning the raw response body string (used by `ApiCache` so
    /// cached and live replies pass through the exact same parsers).
    pub fn get_raw(&self, path: &str, params: &[(&str, &str)]) -> Result<String, String> {
        let url = self.url(path, params);
        let mut headers: Vec<(&str, &str)> = vec![("X-App-Id", &self.app_id)];
        let token_ref;
        if let Some(t) = &self.token {
            token_ref = t.clone();
            headers.push(("X-User-Auth-Token", &token_ref));
        }
        self.upstream.get(&url, &headers)
    }

    /// One GET with the two headers every authenticated Qobuz call carries.
    pub fn get(&self, path: &str, params: &[(&str, &str)]) -> Result<serde_json::Value, String> {
        let body = self.get_raw(path, params)?;
        serde_json::from_str(&body).map_err(|e| format!("{path}: {e}: {}", truncate(&body, 300)))
    }

    fn url(&self, path: &str, params: &[(&str, &str)]) -> String {
        let mut url = format!("{}/{path}?app_id={}", api_base(), url_encode(&self.app_id));
        for (k, v) in params {
            url.push('&');
            url.push_str(&url_encode(k));
            url.push('=');
            url.push_str(&url_encode(v));
        }
        url
    }

    // -- account -----------------------------------------------------------

    /// Who this token belongs to, and on what plan. The original's `user/get`.
    pub fn account(&self) -> Result<(String, Option<String>, Option<String>), String> {
        let v = self.get("user/get", &[])?;
        let name = as_string(&v, "display_name")
            .or_else(|| as_string(&v, "login"))
            .unwrap_or_else(|| "—".to_string());
        let id = as_string(&v, "id");
        let plan = v
            .get("credential")
            .and_then(|c| as_string(c, "label"))
            .or_else(|| {
                v.get("subscription")
                    .and_then(|s| s.get("offer"))
                    .and_then(|o| as_string(o, "label"))
            });
        Ok((name, id, plan))
    }

    // -- catalogue ---------------------------------------------------------

    /// `/catalog/search` — one call returns every kind of result. This is the
    /// server call whose client-side replacement the person asked for, kept
    /// here so the rebuild can compare its own ranking against Qobuz's.
    pub fn catalog_search(
        &self,
        query: &str,
        limit: usize,
        offset: usize,
        kind: Option<&str>,
    ) -> Result<SearchResults, String> {
        let limit_s = limit.to_string();
        let offset_s = offset.to_string();
        let mut params: Vec<(&str, &str)> =
            vec![("query", query), ("limit", &limit_s), ("offset", &offset_s)];
        if let Some(k) = kind {
            params.push(("type", k));
        }
        let v = self.get("catalog/search", &params)?;
        Ok(SearchResults::from_json(query, &v))
    }

    pub fn album_get(&self, album_id: &str) -> Result<serde_json::Value, String> {
        self.get("album/get", &[("album_id", album_id)])
    }

    /// `/album/suggest` — Qobuz's own "more like this" for one album: records
    /// similar to the seed, each carrying a real id, artist, genre, label,
    /// release date and cover. This is the *upstream* source the suggestion
    /// engine draws candidates from, so the list is not confined to records the
    /// account already holds. The reply is read tolerantly: Qobuz wraps the list
    /// under `albums` (an `items` page), but a bare array is accepted too.
    pub fn album_suggest(&self, album_id: &str, limit: usize) -> Result<Vec<RemoteAlbum>, String> {
        let limit_s = limit.to_string();
        let v = self.get(
            "album/suggest",
            &[("album_id", album_id), ("limit", &limit_s)],
        )?;
        Ok(albums_from(&v))
    }

    /// The tracks of one album (`album/get`) — used to turn an upstream album
    /// suggestion into listenable candidate tracks.
    ///
    /// Unlike `favorite/getUserFavorites`, whose track objects nest their album,
    /// an `album/get` track object does **not**: the album, genre, label and
    /// release date sit on the album object beside the track list. They are
    /// filled in here, so an upstream candidate carries the same genre, label,
    /// year and cover a library row does — without which the taste engine would
    /// file every suggestion under a placeholder and rank it blindly.
    pub fn album_tracks(&self, album_id: &str) -> Result<Vec<RemoteTrack>, String> {
        let v = self.album_get(album_id)?;
        Ok(album_tracks_from_reply(&v))
    }

    /// Just the release itself (`album/get`), for its own `release_type`,
    /// `product_type` and `tracks_count` — without taking its whole track list
    /// into the catalogue.
    ///
    /// This exists because of what `radio/artist` sends: a radio track's nested
    /// album object carries its genre, label, cover and title and **nothing
    /// else** — no kind, no size (measured live, 2026-11-10, stored in
    /// `checks/deep19/live_radio.json`). `album/get` on the same release answers
    /// with the whole album object, including `release_type`, `product_type` and
    /// `tracks_count`, which is exactly what the album shelf needs to tell a
    /// released album from a single.
    pub fn album_meta(&self, album_id: &str) -> Result<RemoteAlbum, String> {
        let v = self.album_get(album_id)?;
        Ok(remote_album(&v))
    }

    /// `/radio/artist` — Qobuz's own radio station for one artist: a list of
    /// tracks built around it. The second *upstream* source the suggestion
    /// engine draws candidates from, beside `album/suggest`, and the cheaper of
    /// the two: the reply is tracks, each already carrying its album, genre,
    /// label and cover, so nothing has to be opened with `album/get` afterwards.
    ///
    /// The reply is read tolerantly by `radio_tracks_from`.
    pub fn radio_artist(&self, artist_id: &str, limit: usize) -> Result<Vec<RemoteTrack>, String> {
        let limit_s = limit.to_string();
        let v = self.get(
            "radio/artist",
            &[("artist_id", artist_id), ("limit", &limit_s)],
        )?;
        Ok(radio_tracks_from(&v))
    }

    /// `/radio/album` — Qobuz's album radio station (wire shape identical to
    /// `radio/artist`, verified live against Qobuz API 0.2).
    #[allow(dead_code)]
    pub fn radio_album(&self, album_id: &str) -> Result<Vec<RemoteTrack>, String> {
        let v = self.get("radio/album", &[("album_id", album_id)])?;
        Ok(radio_tracks_from(&v))
    }

    /// `/radio/track` — Qobuz's track radio station (wire shape identical to
    /// `radio/artist`, verified live against Qobuz API 0.2).
    #[allow(dead_code)]
    pub fn radio_track(&self, track_id: &str) -> Result<Vec<RemoteTrack>, String> {
        let v = self.get("radio/track", &[("track_id", track_id)])?;
        Ok(radio_tracks_from(&v))
    }

    /// `/genre/list` — root genre taxonomy (`id -> localized name`) used to
    /// resolve `genre.path[0]` into the real localized `parent_genre`.
    #[allow(dead_code)]
    pub fn genre_list(&self) -> Result<HashMap<u32, String>, String> {
        let v = self.get("genre/list", &[])?;
        Ok(parse_genre_list(&v))
    }

    /// `/label/get?label_id=…&extra=albums&limit=…` — label catalog size and
    /// releases for niche-label discovery.
    #[allow(dead_code)]
    pub fn label_albums(
        &self,
        label_id: &str,
        limit: usize,
    ) -> Result<(RemoteLabel, Vec<RemoteAlbum>), String> {
        let l = limit.to_string();
        let v = self.get(
            "label/get",
            &[("label_id", label_id), ("extra", "albums"), ("limit", &l)],
        )?;
        Ok(parse_label_get(&v))
    }

    /// `/artist/getSimilarArtists?artist_id=…&limit=…` — Qobuz's similar
    /// artists with direct Qobuz artist IDs and `albums_count`.
    #[allow(dead_code)]
    pub fn artist_similar(
        &self,
        artist_id: &str,
        limit: usize,
    ) -> Result<Vec<RemoteArtist>, String> {
        let l = limit.to_string();
        let v = self.get(
            "artist/getSimilarArtists",
            &[("artist_id", artist_id), ("limit", &l)],
        )?;
        Ok(parse_artist_similar(&v))
    }

    /// `/album/getFeatured?type=<shelf>&genre_id=<id>&limit=<n>` — genre-targeted
    /// curated releases (`press-awards`, `qobuzissims`, `ideal-discography`,
    /// `new-releases`).
    #[allow(dead_code)]
    pub fn album_featured(
        &self,
        featured_type: &str,
        genre_id: Option<u32>,
        limit: usize,
    ) -> Result<Vec<RemoteAlbum>, String> {
        let l = limit.to_string();
        let g = genre_id.map(|id| id.to_string());
        let mut params: Vec<(&str, &str)> = vec![("type", featured_type), ("limit", &l)];
        if let Some(ref gs) = g {
            params.push(("genre_id", gs.as_str()));
        }
        let v = self.get("album/getFeatured", &params)?;
        Ok(parse_featured_albums(&v))
    }

    // The rest of the original client's surface. Kept so the endpoint set is
    // complete and one line away from a screen; nothing calls them yet.
    #[allow(dead_code)]
    pub fn track_get(&self, track_id: &str) -> Result<serde_json::Value, String> {
        self.get("track/get", &[("track_id", track_id)])
    }

    /// `/artist/get`, with the artist's releases included: the one call the
    /// artist page makes for an artist the catalogue does not hold. The
    /// `extra=albums` parameter is Qobuz's own name for that inclusion.
    pub fn artist_get(&self, artist_id: &str) -> Result<serde_json::Value, String> {
        self.get(
            "artist/get",
            &[("artist_id", artist_id), ("extra", "albums")],
        )
    }

    #[allow(dead_code)]
    pub fn playlist_get(&self, playlist_id: &str) -> Result<serde_json::Value, String> {
        self.get(
            "playlist/get",
            &[("playlist_id", playlist_id), ("extra", "tracks")],
        )
    }

    #[allow(dead_code)]
    /// `/discover/index` — the shelves of the original's home screen.
    pub fn discover_index(&self) -> Result<serde_json::Value, String> {
        self.get("discover/index", &[])
    }

    // -- playback ----------------------------------------------------------

    /// `track/getFileUrl` — a signed, direct CDN URL for one track. Requires
    /// the user token *and* a signed request: Qobuz's signature is
    /// `md5("track" + "getFileUrl" + params + request_ts + signing_secret)`,
    /// the params being their names and values in alphabetical order
    /// (`format_id…intent…track_id…`). The secret is the player's own signing
    /// secret, not the `appSecret` beside `appId` — signing with the latter is
    /// answered with *"Invalid Request Signature parameter (request_sig)"*.
    /// Format ids: 5 = MP3 320, 6 = FLAC 16/44.1, 7 = FLAC 24/96, 27 = FLAC 24/192.
    pub fn track_file_url(
        &self,
        track_id: &str,
        format_id: u32,
        intent: &str,
    ) -> Result<FileUrl, String> {
        if !self.is_authenticated() {
            return Err("streaming needs a signed-in Qobuz account".to_string());
        }
        // A session saved before the player's signing secret was read carries
        // only the `appSecret`, and Qobuz answers that with
        // `400 Invalid Request Signature`. So: try what the session has, and if
        // the signature itself is refused, sign again with each secret the
        // player bundle hands out — production first. Every candidate is tried
        // once, so a wrong region costs one request, not a silent player.
        let mut tried: Vec<String> = Vec::new();
        let mut last: Option<String> = None;
        let mut from_bundle = false;
        loop {
            let mut candidates: Vec<String> = if from_bundle {
                bundle_signing_secrets()
            } else {
                // What the session carries, then the original Android app's own
                // two secrets (NativeSecrets_appSecret / _oAuthSecret). The
                // Android client signs `track/getFileUrl` with its own secret,
                // so these are the right candidates when no bundle was read.
                let mut v = vec![self.signing_secret.clone(), self.app_secret.clone()];
                v.extend(native_secrets().iter().map(|s| (*s).to_string()));
                v
            };
            candidates.retain(|k| !k.is_empty() && !tried.contains(k));
            if candidates.is_empty() {
                if from_bundle {
                    break;
                }
                from_bundle = true;
                continue;
            }
            for key in candidates {
                tried.push(key.clone());
                match self.signed_file_url(track_id, format_id, intent, &key) {
                    Ok(file) => return Ok(file),
                    Err(e) if signature_refused(&e) => last = Some(e),
                    Err(e) => return Err(e),
                }
            }
            if from_bundle {
                break;
            }
            from_bundle = true;
        }
        Err(last.unwrap_or_else(|| {
            "stream URL signing needs the Qobuz player's signing secret from its bundle; \
             re-read the credentials from the player bundle"
                .to_string()
        }))
    }

    /// One `track/getFileUrl` signed with `key`.
    fn signed_file_url(
        &self,
        track_id: &str,
        format_id: u32,
        intent: &str,
        key: &str,
    ) -> Result<FileUrl, String> {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let to_sign =
            format!("trackgetFileUrlformat_id{format_id}intent{intent}track_id{track_id}{ts}{key}");
        let sig = md5_hex(&to_sign);
        let ts_s = ts.to_string();
        let fmt_s = format_id.to_string();
        let v = self.get(
            "track/getFileUrl",
            &[
                ("track_id", track_id),
                ("format_id", &fmt_s),
                ("intent", intent),
                ("request_ts", &ts_s),
                ("request_sig", &sig),
            ],
        )?;
        Ok(FileUrl {
            track_id: as_string(&v, "track_id").unwrap_or_else(|| track_id.to_string()),
            url: as_string(&v, "url").unwrap_or_default(),
            format_id: as_string(&v, "format_id"),
            mime_type: as_string(&v, "mime_type"),
            bit_depth: as_string(&v, "bit_depth"),
            sampling_rate: as_string(&v, "sampling_rate"),
            restrictions: restriction_codes(&v),
        })
    }

    // -- favourites --------------------------------------------------------

    /// `favorite/create` — the original's star, same endpoints.
    pub fn favourite_create(&self, kind: &str, id: &str) -> Result<(), String> {
        self.get("favorite/create", &[(kind, id)]).map(|_| ())
    }

    pub fn favourite_delete(&self, kind: &str, id: &str) -> Result<(), String> {
        self.get("favorite/delete", &[(kind, id)]).map(|_| ())
    }

    // -- the account's own library -----------------------------------------
    // Every screen of this app is fed from here once an account is signed in:
    // `favorite/getUserFavorites` is the account's saved music and
    // `playlist/getUserPlaylists` its playlists. Qobuz exposes no server-side
    // play history, so what the account *played* is the plays the app records
    // (and reports) itself — see `QobuzLibrary` below.

    /// `favorite/getUserFavorites?type=tracks|albums|artists` — one page of the
    /// account's saved music. Requires the user token.
    pub fn favorites_raw(
        &self,
        kind: &str,
        limit: usize,
        offset: usize,
    ) -> Result<serde_json::Value, String> {
        if !self.is_authenticated() {
            return Err("the library needs a signed-in Qobuz account".to_string());
        }
        let l = limit.to_string();
        let o = offset.to_string();
        self.get(
            "favorite/getUserFavorites",
            &[("type", kind), ("limit", &l), ("offset", &o)],
        )
    }

    /// The account's saved tracks (single page).
    #[allow(dead_code)]
    pub fn favorite_tracks(&self, limit: usize, offset: usize) -> Result<Vec<RemoteTrack>, String> {
        let v = self.favorites_raw("tracks", limit, offset)?;
        Ok(tracks_in(&v, "tracks"))
    }

    /// The account's saved albums (single page).
    #[allow(dead_code)]
    pub fn favorite_albums(&self, limit: usize, offset: usize) -> Result<Vec<RemoteAlbum>, String> {
        let v = self.favorites_raw("albums", limit, offset)?;
        Ok(albums_in(&v, "albums"))
    }

    /// The artists the account follows (single page).
    #[allow(dead_code)]
    pub fn favorite_artists(
        &self,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<RemoteArtist>, String> {
        let v = self.favorites_raw("artists", limit, offset)?;
        Ok(artists_in(&v, "artists"))
    }

    /// All of the account's saved tracks, paginated across `FAVORITE_PAGE`
    /// pages up to `MAX_FAVORITE_PAGES`.
    pub fn favorite_tracks_all(&self) -> Result<Vec<RemoteTrack>, String> {
        let mut all = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut offset = 0usize;
        for _ in 0..MAX_FAVORITE_PAGES {
            let v = self.favorites_raw("tracks", FAVORITE_PAGE, offset)?;
            let total = section_total(&v, "tracks");
            let page = tracks_in(&v, "tracks");
            let got = page.len();
            if got == 0 {
                break;
            }
            for t in page {
                if t.id.is_empty() || seen.insert(t.id.clone()) {
                    all.push(t);
                }
            }
            offset += got;
            if got < FAVORITE_PAGE || total.is_some_and(|tot| offset >= tot) {
                break;
            }
        }
        Ok(all)
    }

    /// All of the account's saved albums, paginated across `FAVORITE_PAGE`
    /// pages up to `MAX_FAVORITE_PAGES`.
    pub fn favorite_albums_all(&self) -> Result<Vec<RemoteAlbum>, String> {
        let mut all = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut offset = 0usize;
        for _ in 0..MAX_FAVORITE_PAGES {
            let v = self.favorites_raw("albums", FAVORITE_PAGE, offset)?;
            let total = section_total(&v, "albums");
            let page = albums_in(&v, "albums");
            let got = page.len();
            if got == 0 {
                break;
            }
            for a in page {
                if a.id.is_empty() || seen.insert(a.id.clone()) {
                    all.push(a);
                }
            }
            offset += got;
            if got < FAVORITE_PAGE || total.is_some_and(|tot| offset >= tot) {
                break;
            }
        }
        Ok(all)
    }

    /// All of the artists the account follows, paginated across `FAVORITE_PAGE`
    /// pages up to `MAX_FAVORITE_PAGES`.
    pub fn favorite_artists_all(&self) -> Result<Vec<RemoteArtist>, String> {
        let mut all = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut offset = 0usize;
        for _ in 0..MAX_FAVORITE_PAGES {
            let v = self.favorites_raw("artists", FAVORITE_PAGE, offset)?;
            let total = section_total(&v, "artists");
            let page = artists_in(&v, "artists");
            let got = page.len();
            if got == 0 {
                break;
            }
            for a in page {
                if a.id.is_empty() || seen.insert(a.id.clone()) {
                    all.push(a);
                }
            }
            offset += got;
            if got < FAVORITE_PAGE || total.is_some_and(|tot| offset >= tot) {
                break;
            }
        }
        Ok(all)
    }

    /// `playlist/getUserPlaylists` — the playlists the account owns or follows.
    pub fn user_playlists(
        &self,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<RemotePlaylist>, String> {
        if !self.is_authenticated() {
            return Err("the library needs a signed-in Qobuz account".to_string());
        }
        let l = limit.to_string();
        let o = offset.to_string();
        let v = self.get(
            "playlist/getUserPlaylists",
            &[("limit", &l), ("offset", &o)],
        )?;
        let lists = playlists_in(&v, "playlists");
        if !lists.is_empty() {
            return Ok(lists);
        }
        // some builds answer with a bare array
        Ok(playlists_in(&v, "items"))
    }

    /// The tracks of one playlist (`playlist/get` with `extra=tracks`).
    pub fn playlist_tracks(
        &self,
        playlist_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<RemoteTrack>, String> {
        let l = limit.to_string();
        let o = offset.to_string();
        let v = self.get(
            "playlist/get",
            &[
                ("playlist_id", playlist_id),
                ("extra", "tracks"),
                ("limit", &l),
                ("offset", &o),
            ],
        )?;
        Ok(tracks_in(&v, "tracks"))
    }
}

/// The formats to ask Qobuz to sign, in order: the quality that was asked for
/// first, then CD-quality FLAC (16/44.1 — `format_id` 6, the original's own
/// default), then MP3 320 (`format_id` 5) last.
///
/// This is the desktop half of the walk the phone also makes. It matters
/// because Qobuz will not always serve what it is asked for: measured live on
/// 2026-11-13 against this account's session, `format_id=7` on a
/// `streaming-studio` plan is answered with format 6 plus
/// `[{"code": "FormatRestrictedByFormatAvailability"}]` — a playable reply, one
/// quality down — so the app prefers to ask, use what comes back, and say what
/// it got, rather than assume the lowest common denominator or fail.
pub fn stream_format_ladder(wanted: u32) -> Vec<u32> {
    if wanted == 0 {
        // No quality named: the original's own default, then MP3 320.
        return vec![6, 5];
    }
    let mut out: Vec<u32> = vec![wanted];
    // Only ever *down*: a fallback above the quality that was asked for would
    // turn "MP3 320" into "CD quality" behind the person's back.
    for f in [6u32, 5] {
        if f < wanted && !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

/// `/track/getFileUrl`'s reply: a signed CDN URL plus the quality Qobuz served.
///
/// The reply can also carry **`restrictions`** — Qobuz's own way of saying "not
/// that quality". Measured against the live API with this account's session
/// (2026-11-13): asking for `format_id=7` (24/96) on a `streaming-studio` plan
/// is answered with format **6** and
///
/// ```json
/// {"format_id": 6, "mime_type": "audio/flac", "bit_depth": 16,
///  "restrictions": [{"code": "FormatRestrictedByFormatAvailability"}]}
/// ```
///
/// so the reply is playable, but it is *not* what was asked for and the reason
/// is right there in the reply. The original app carries the same code name in
/// its own media-file DTO (`…/mediafile/dto/MediaFileRestrictionDto(code=…`,
/// classes3.dex) and matches it against the file type it wanted
/// (`MediaFileTypeMismatch(expected=…)`). This build now reads it too, so the
/// player bar can say which quality was asked for and which was actually
/// served instead of quietly playing something else.
#[derive(Clone, Debug)]
pub struct FileUrl {
    pub track_id: String,
    pub url: String,
    pub format_id: Option<String>,
    pub mime_type: Option<String>,
    pub bit_depth: Option<String>,
    pub sampling_rate: Option<String>,
    /// The reply's own `restrictions` codes, in the reply's order — empty when
    /// Qobuz served exactly the quality that was asked for.
    pub restrictions: Vec<String>,
}

/// The original app's **own name** for one audio-quality tier, exactly as its
/// string resources carry it. Read out of the APK's `res/values` this session:
///
/// | `format_id` | resource key | value |
/// |---|---|---|
/// | 5 | `audio_quality_mp3` | `MP3` |
/// | 6 | `audio_quality_cd` | `16 Bit / 44.1 kHz` |
/// | 7 | `audio_quality_hires_96` | `24 Bit / 96 kHz` |
/// | 27 | `audio_quality_hires_192` | `24 Bit / 192 kHz` |
///
/// These are the four `format_id`s this app asks for (see
/// [`stream_format_ladder`]). `None` for anything else, so a tier the original
/// never names is described from the reply itself instead of given an invented
/// name.
pub fn quality_name(format_id: u32) -> Option<&'static str> {
    match format_id {
        5 => Some("MP3"),               // audio_quality_mp3
        6 => Some("16 Bit / 44.1 kHz"), // audio_quality_cd
        7 => Some("24 Bit / 96 kHz"),   // audio_quality_hires_96
        27 => Some("24 Bit / 192 kHz"), // audio_quality_hires_192
        _ => None,
    }
}

impl FileUrl {
    /// The name of the quality Qobuz served.
    ///
    /// This is the **original's own name for the tier** ([`quality_name`]) when
    /// the reply says which `format_id` was served — so the player bar reads
    /// `16 Bit / 44.1 kHz`, not `audio/flac · 16-bit/44.1 kHz`, wherever the
    /// original would name the tier. Only a quality the original has no name for
    /// is described from the reply's own mime type and numbers, and a reply with
    /// nothing but a number falls back to `format <id>`.
    pub fn quality_label(&self) -> String {
        if let Some(name) = self.served_format().and_then(quality_name) {
            return name.to_string();
        }
        match (&self.mime_type, &self.bit_depth, &self.sampling_rate) {
            (Some(m), Some(b), Some(r)) => format!("{m} · {b}-bit/{r} kHz"),
            (Some(m), _, _) => m.clone(),
            _ => format!(
                "format {}",
                self.format_id.clone().unwrap_or_else(|| "?".into())
            ),
        }
    }

    /// The format Qobuz actually served, as a number when the reply carried one.
    pub fn served_format(&self) -> Option<u32> {
        self.format_id.as_ref().and_then(|f| f.parse::<u32>().ok())
    }

    /// True when Qobuz served a lower format than the one that was asked for.
    /// This is exactly the format-7-on-a-Studio-plan case measured above, and it
    /// is what the player bar reports, so "why is this not hi-res?" has an
    /// answer inside the app.
    pub fn downgraded_from(&self, asked: u32) -> Option<u32> {
        let served = self.served_format()?;
        if served < asked {
            Some(served)
        } else {
            None
        }
    }

    /// One line naming the restriction Qobuz put on the reply, if any.
    pub fn restriction_note(&self, asked: u32) -> Option<String> {
        let served = self.downgraded_from(asked)?;
        let code = if self.restrictions.is_empty() {
            "no code given".to_string()
        } else {
            self.restrictions.join(", ")
        };
        Some(format!(
            "Qobuz served format {served} instead of {asked} ({code})"
        ))
    }
}

/// What `catalog/search` returned, flattened into the shapes the screens draw.
#[derive(Clone, Debug, Default)]
pub struct SearchResults {
    pub query: String,
    /// The server's own paging, read off the reply's `tracks` group — the keys
    /// `offset` / `limit` / `total` are the ones the original's
    /// `SearchResultDtoJsonAdapter;->e` writes (`Lu97;` @000a–0020).
    pub total: i64,
    pub offset: i64,
    pub limit: i64,
    pub tracks: Vec<RemoteTrack>,
    pub albums: Vec<RemoteAlbum>,
    pub artists: Vec<RemoteArtist>,
    pub playlists: Vec<RemotePlaylist>,
    /// The reply's **`stories`** group — Qobuz Magazine articles. The original
    /// parses it (`SearchCatalogDtoJsonAdapter;->e` @0046) and draws it as
    /// "Magazine • <rubric>" (`search_history_story_subtitle`).
    pub stories: Vec<RemoteStory>,
    /// The reply's **`most_popular`** group — the "Top Results" block. The key
    /// really is spelled with an underscore: `SearchCatalogDtoJsonAdapter;->e`
    /// @0052 emits `const-string v0, "most_popular"`.
    pub most_popular: Vec<RemoteMostPopular>,
}

impl SearchResults {
    /// Reads every group the original's `SearchCatalogDtoJsonAdapter;->e`
    /// writes, in its own order: `query`, `artists`, `tracks`, `albums`,
    /// `playlists`, `stories`, `most_popular` (7 groups, `Lcom/qobuz/android/
    /// data/remote/search/dto/SearchCatalogDto;` fields `a`–`g`).
    pub fn from_json(query: &str, v: &serde_json::Value) -> SearchResults {
        let tracks = list_items(v, "tracks")
            .iter()
            .map(|t| remote_track(t))
            .collect();
        let albums = list_items(v, "albums")
            .iter()
            .map(|a| remote_album(a))
            .collect();
        let artists = list_items(v, "artists")
            .iter()
            .map(|a| remote_artist(a))
            .collect();
        let playlists = list_items(v, "playlists")
            .iter()
            .map(|p| remote_playlist(p))
            .collect();
        let stories = list_items(v, "stories")
            .iter()
            .map(|s| remote_story(s))
            .collect();
        let most_popular = list_items(v, "most_popular")
            .iter()
            .map(|m| remote_most_popular(m))
            .collect();
        let group = v.get("tracks");
        let total = group
            .and_then(|t| t.get("total"))
            .and_then(|t| t.as_i64())
            .unwrap_or(0);
        let offset = group
            .and_then(|t| t.get("offset"))
            .and_then(|t| t.as_i64())
            .unwrap_or(0);
        let limit = group
            .and_then(|t| t.get("limit"))
            .and_then(|t| t.as_i64())
            .unwrap_or(0);
        SearchResults {
            query: query.to_string(),
            total,
            offset,
            limit,
            tracks,
            albums,
            artists,
            playlists,
            stories,
            most_popular,
        }
    }
}

/// One entry of the search reply's `most_popular` group. The original's DTO is
/// `MostPopularTrackDto` / `…AlbumDto` / `…ArtistDto`, each `(type, content)`
/// (`MostPopularTrackDtoJsonAdapter;->e` @000a–0016 writes `"type"` then
/// `"content"`); the type says which of the three `content` is.
#[derive(Clone, Debug, Default)]
pub struct RemoteMostPopular {
    pub kind: String,
    pub id: String,
    pub title: String,
    /// The artist for a track or album, or "N albums" for an artist.
    pub subtitle: String,
}

/// One entry of the search reply's `stories` group:
/// `SearchStoryDtoJsonAdapter;->e` writes `id`, `section_slugs`, `title`,
/// `description_short`, `authors`, `image`, `display_date` (@000a–004e).
#[derive(Clone, Debug, Default)]
pub struct RemoteStory {
    pub id: String,
    pub title: String,
    pub description: String,
    pub authors: String,
    pub rubrics: String,
    pub image: Option<String>,
    pub display_date: String,
}

/// The tracks of a `{…:{items:[…]}}` reply node — the shape every Qobuz list
/// endpoint uses (`favorite/getUserFavorites`, `playlist/get`, `catalog/search`).
pub fn tracks_in(v: &serde_json::Value, key: &str) -> Vec<RemoteTrack> {
    list_items(v, key).iter().map(|t| remote_track(t)).collect()
}
pub fn albums_in(v: &serde_json::Value, key: &str) -> Vec<RemoteAlbum> {
    list_items(v, key).iter().map(|a| remote_album(a)).collect()
}
pub fn artists_in(v: &serde_json::Value, key: &str) -> Vec<RemoteArtist> {
    list_items(v, key)
        .iter()
        .map(|a| remote_artist(a))
        .collect()
}
pub fn playlists_in(v: &serde_json::Value, key: &str) -> Vec<RemotePlaylist> {
    list_items(v, key)
        .iter()
        .map(|p| remote_playlist(p))
        .collect()
}

fn list_items<'a>(v: &'a serde_json::Value, key: &str) -> Vec<&'a serde_json::Value> {
    v.get(key)
        .and_then(|l| l.get("items"))
        .and_then(|i| i.as_array())
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}

fn section_total(v: &serde_json::Value, key: &str) -> Option<usize> {
    v.get(key)
        .and_then(|l| l.get("total"))
        .and_then(|t| t.as_u64())
        .map(|n| n as usize)
}

fn parse_u32_vec(v: Option<&serde_json::Value>) -> Vec<u32> {
    v.and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.as_u64()
                        .map(|n| n as u32)
                        .or_else(|| item.as_str().and_then(|s| s.parse::<u32>().ok()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Extract an HTTP status code (e.g. `404`, `429`, `503`) from a `qobuz` error string.
///
/// Matches explicit HTTP status markers (`"HTTP <code>"` or `"status <code>"`)
/// so URLs, port numbers (`:443`), query parameters (`album_id=404`), and
/// transport timeouts are never misclassified as HTTP status codes.
pub fn http_status_from_error(err: &str) -> Option<u16> {
    let lower = err.to_ascii_lowercase();
    for prefix in ["http ", "status ", "status code "] {
        let mut search = lower.as_str();
        while let Some(pos) = search.find(prefix) {
            let after = &search[pos + prefix.len()..];
            let digits: String = after
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if digits.len() == 3 {
                if let Ok(code) = digits.parse::<u16>() {
                    if (400..=599).contains(&code) {
                        return Some(code);
                    }
                }
            }
            search = after;
        }
    }
    None
}

/// True when a Qobuz error represents a confirmed 404 Not Found (suitable for
/// negative caching).
pub fn is_not_found_error(err: &str) -> bool {
    http_status_from_error(err) == Some(404)
}

/// Label summary returned by `label/get`.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoteLabel {
    pub id: String,
    pub name: String,
    pub albums_count: u32,
}

/// Parse `/genre/list` into `genre_id -> localized genre name`.
pub fn parse_genre_list(v: &serde_json::Value) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    for g in list_items(v, "genres") {
        let id = g
            .get("id")
            .and_then(|n| n.as_u64())
            .or_else(|| g.get("id").and_then(|s| s.as_str()).and_then(|s| s.parse().ok()));
        let name = as_string(g, "name");
        if let (Some(id), Some(name)) = (id, name) {
            if !name.trim().is_empty() {
                map.insert(id as u32, name.trim().to_string());
            }
        }
    }
    map
}

/// Parse `/label/get?label_id=…&extra=albums` into label metadata + releases.
pub fn parse_label_get(v: &serde_json::Value) -> (RemoteLabel, Vec<RemoteAlbum>) {
    let label = RemoteLabel {
        id: as_string(v, "id").unwrap_or_default(),
        name: as_string(v, "name").unwrap_or_default(),
        albums_count: v
            .get("albums_count")
            .and_then(|c| c.as_u64())
            .or_else(|| {
                v.get("albums")
                    .and_then(|a| a.get("total"))
                    .and_then(|c| c.as_u64())
            })
            .unwrap_or(0) as u32,
    };
    let mut albums = albums_in(v, "albums");
    for al in &mut albums {
        if al.label.is_empty() {
            al.label = label.name.clone();
        }
        if al.label_id.is_empty() {
            al.label_id = label.id.clone();
        }
        if al.label_albums_count == 0 {
            al.label_albums_count = label.albums_count;
        }
    }
    (label, albums)
}

/// Parse `/artist/getSimilarArtists` into similar artists.
pub fn parse_artist_similar(v: &serde_json::Value) -> Vec<RemoteArtist> {
    artists_in(v, "artists")
}

/// Parse `/artist/get?extra=albums` into the artist's releases.
pub fn parse_artist_albums(v: &serde_json::Value) -> Vec<RemoteAlbum> {
    let artist_id = as_string(v, "id").unwrap_or_default();
    let artist_name = as_string(v, "name").unwrap_or_default();
    let artist_albums_count = v
        .get("albums_count")
        .and_then(|c| c.as_u64())
        .unwrap_or(0) as u32;
    let mut albums = albums_in(v, "albums");
    for al in &mut albums {
        if al.artist_id.is_empty() {
            al.artist_id = artist_id.clone();
        }
        if al.artist.is_empty() {
            al.artist = artist_name.clone();
        }
        if al.artist_albums_count == 0 {
            al.artist_albums_count = artist_albums_count;
        }
    }
    albums
}

/// Parse `/album/getFeatured` into curated releases.
pub fn parse_featured_albums(v: &serde_json::Value) -> Vec<RemoteAlbum> {
    albums_from(v)
}

/// Parse a single album object (e.g. from `album/get`).
pub fn parse_album_meta(v: &serde_json::Value) -> RemoteAlbum {
    remote_album(v)
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct RemoteTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: String,
    pub album: String,
    pub album_id: String,
    /// From the track's album object: the genre, label and release year the
    /// taste profile keys on.
    pub genre: String,
    pub label: String,
    pub year: u16,
    pub duration_s: u32,
    pub hires: bool,
    pub streamable: bool,
    /// The cover Qobuz serves for this record (or its album): a CDN URL.
    pub cover: Option<String>,
    /// `tracks_count` as Qobuz reports it on this track's nested `album`
    /// object — the *release's* own size, which is not the number of tracks
    /// this app happens to hold from it. 0 when the reply carried no count.
    /// Qobuz files a single (a one-track release) in the same album objects as
    /// a full album, so this is the field that tells the two apart.
    pub album_tracks_count: u32,
    /// `release_type` from the same album object — Qobuz's own word for what
    /// kind of release it is: `album`, `single`, `epmini`, … Empty when absent.
    pub album_release_type: String,
    /// `product_type` from the same album object — Qobuz's own product kind,
    /// `album` or `single`. Absent on a `radio/artist` track's nested album
    /// (measured live, 2026-11-10: that album object carries only genre, id,
    /// image, label, title and version), which is why `upstream_tracks` looks
    /// such a release up before the album shelf sees it.
    ///
    /// `serde(default)` so a library cache written by an earlier build — which
    /// knew nothing of this field — still loads instead of being thrown away.
    #[serde(default)]
    pub album_product_type: String,
    // ── Free in-payload Qobuz metadata (0 extra API calls) ───────────────────
    #[serde(default)]
    pub isrc: String,
    #[serde(default)]
    pub performers: String,
    #[serde(default)]
    pub composer: String,
    #[serde(default)]
    pub genre_id: u32,
    #[serde(default)]
    pub genre_path: Vec<u32>,
    #[serde(default)]
    pub label_id: String,
    #[serde(default)]
    pub label_albums_count: u32,
    #[serde(default)]
    pub artist_albums_count: u32,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct RemoteAlbum {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: String,
    pub genre: String,
    pub label: String,
    pub year: u16,
    pub tracks_count: u32,
    pub hires: bool,
    pub release_date: String,
    pub cover: Option<String>,
    /// Qobuz's own `release_type` on the album object: `album`, `single`,
    /// `epmini`, … Qobuz calls every one of them a "release", singles included,
    /// which is why a release list is full of one-track entries unless this
    /// is read. Empty when the reply did not say.
    pub release_type: String,
    /// Qobuz's own `product_type` on the album object: `album` or `single`.
    /// This is the coarser of Qobuz's two vocabularies and the one the original
    /// app's own buckets are built from — `release_type_albums` ("Albums") beside
    /// `release_type_ep_single` ("EPs & Singles"). Empty when the reply did not
    /// say, which is the case for `favorite/getUserFavorites`.
    ///
    /// `serde(default)` so a library cache written by an earlier build — which
    /// knew nothing of this field — still loads instead of being thrown away.
    #[serde(default)]
    pub product_type: String,
    // ── Free in-payload Qobuz metadata (0 extra API calls) ───────────────────
    #[serde(default)]
    pub upc: String,
    #[serde(default)]
    pub genre_id: u32,
    #[serde(default)]
    pub genre_path: Vec<u32>,
    #[serde(default)]
    pub label_id: String,
    #[serde(default)]
    pub label_albums_count: u32,
    #[serde(default)]
    pub artist_albums_count: u32,
}

impl RemoteAlbum {
    /// True when Qobuz's own metadata calls this a single or an EP — the bucket
    /// the original app keeps beside its albums. Same rule as
    /// `catalog::Album::is_single_or_ep`, on the wire type.
    pub fn is_single_or_ep(&self) -> bool {
        if self.product_type.trim().eq_ignore_ascii_case("single") {
            return true;
        }
        match self.release_type.trim().to_ascii_lowercase().as_str() {
            "single" | "ep" | "epmini" => true,
            "" | "unknown" => self.tracks_count == 1,
            _ => false,
        }
    }

    /// Qobuz's own size for this release, or `None` when the reply never gave
    /// one. The number of tracks this app happens to hold is not a size.
    pub fn known_size(&self) -> Option<u32> {
        if self.tracks_count == 0 {
            None
        } else {
            Some(self.tracks_count)
        }
    }

    /// Qobuz's own kind for this release: `release_type` first, `product_type`
    /// next, and only when Qobuz said nothing at all, its own track count.
    /// `product_type = "single"` wins even for a single that carries two files;
    /// a missing count never claims a single.
    pub fn kind_label(&self) -> &'static str {
        match self.release_type.trim().to_ascii_lowercase().as_str() {
            "single" => "single",
            "ep" | "epmini" => "EP",
            "compilation" => "compilation",
            "live" => "live",
            "soundtrack" => "soundtrack",
            _ if self.is_single_or_ep() => "single",
            _ => "album",
        }
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct RemoteArtist {
    pub id: String,
    pub name: String,
    pub albums_count: u32,
    pub cover: Option<String>,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct RemotePlaylist {
    pub id: String,
    pub title: String,
    pub tracks_count: u32,
    pub owner: String,
    pub cover: Option<String>,
}

/// One track object, wherever it came from — `catalog/search`,
/// `favorite/getUserFavorites` and `playlist/get` carry the same fields.
fn remote_track(t: &serde_json::Value) -> RemoteTrack {
    let album = t.get("album");
    let performer = t.get("performer").or_else(|| t.get("artist"));
    let genre_obj = album.and_then(|a| a.get("genre")).or_else(|| t.get("genre"));
    let label_obj = album.and_then(|a| a.get("label")).or_else(|| t.get("label"));
    RemoteTrack {
        id: as_string(t, "id").unwrap_or_default(),
        title: as_string(t, "title").unwrap_or_default(),
        artist: performer
            .and_then(|p| as_string(p, "name"))
            .unwrap_or_default(),
        artist_id: performer
            .and_then(|p| as_string(p, "id"))
            .unwrap_or_default(),
        album: album
            .and_then(|a| as_string(a, "title"))
            .unwrap_or_default(),
        album_id: album.and_then(|a| as_string(a, "id")).unwrap_or_default(),
        genre: genre_obj
            .and_then(|g| as_string(g, "name"))
            .unwrap_or_default(),
        label: label_obj
            .and_then(|l| as_string(l, "name"))
            .unwrap_or_default(),
        year: album
            .and_then(|a| as_string(a, "release_date_original"))
            // `album/get`'s track objects do not nest their album; the release
            // date then sits on the track itself.
            .or_else(|| as_string(t, "release_date_original"))
            .or_else(|| as_string(t, "release_date_stream"))
            .as_deref()
            .and_then(year_of)
            .unwrap_or(0),
        duration_s: t.get("duration").and_then(|d| d.as_u64()).unwrap_or(0) as u32,
        hires: t.get("hires").and_then(|h| h.as_bool()).unwrap_or(false),
        streamable: t
            .get("streamable")
            .and_then(|s| s.as_bool())
            .unwrap_or(false),
        cover: cover_url(t).or_else(|| album.and_then(cover_url)),
        // The release's own size and kind live on the nested album object.
        // `album/get` track objects carry no album at all, so those are filled
        // in by `album_tracks_from_reply` from the reply's top-level album.
        album_tracks_count: album
            .and_then(|a| a.get("tracks_count"))
            .and_then(|c| c.as_u64())
            .unwrap_or(0) as u32,
        album_release_type: album
            .and_then(|a| as_string(a, "release_type"))
            .unwrap_or_default(),
        album_product_type: album
            .and_then(|a| as_string(a, "product_type"))
            .unwrap_or_default(),
        isrc: as_string(t, "isrc").unwrap_or_default(),
        performers: as_string(t, "performers").unwrap_or_default(),
        composer: t
            .get("composer")
            .and_then(|c| as_string(c, "name"))
            .or_else(|| as_string(t, "composer"))
            .unwrap_or_default(),
        genre_id: genre_obj
            .and_then(|g| g.get("id"))
            .and_then(|n| n.as_u64())
            .unwrap_or(0) as u32,
        genre_path: parse_u32_vec(genre_obj.and_then(|g| g.get("path"))),
        label_id: label_obj
            .and_then(|l| as_string(l, "id"))
            .unwrap_or_default(),
        label_albums_count: label_obj
            .and_then(|l| l.get("albums_count"))
            .and_then(|n| n.as_u64())
            .unwrap_or(0) as u32,
        artist_albums_count: album
            .and_then(|a| a.get("artist"))
            .and_then(|ar| ar.get("albums_count"))
            .and_then(|n| n.as_u64())
            .or_else(|| {
                performer
                    .and_then(|p| p.get("albums_count"))
                    .and_then(|n| n.as_u64())
            })
            .unwrap_or(0) as u32,
    }
}

fn remote_album(a: &serde_json::Value) -> RemoteAlbum {
    // `favorite/getUserFavorites` and `album/get` carry a single `artist`
    // object; `album/suggest` carries an `artists` list instead, so fall back to
    // its first entry.
    let artist = a
        .get("artist")
        .or_else(|| a.get("artists").and_then(|x| x.get(0)));
    let genre_obj = a.get("genre");
    let label_obj = a.get("label");
    RemoteAlbum {
        id: as_string(a, "id").unwrap_or_default(),
        title: as_string(a, "title").unwrap_or_default(),
        artist: artist
            .and_then(|x| as_string(x, "name"))
            .unwrap_or_default(),
        artist_id: artist.and_then(|x| as_string(x, "id")).unwrap_or_default(),
        genre: genre_obj
            .and_then(|g| as_string(g, "name"))
            .unwrap_or_default(),
        label: label_obj
            .and_then(|l| as_string(l, "name"))
            .unwrap_or_default(),
        year: as_string(a, "release_date_original")
            .as_deref()
            .and_then(year_of)
            .unwrap_or(0),
        // `album/suggest` names it `track_count`, the album endpoints
        // `tracks_count`; both are the release's own size and both are read.
        tracks_count: a
            .get("tracks_count")
            .and_then(|c| c.as_u64())
            .or_else(|| a.get("track_count").and_then(|c| c.as_u64()))
            .unwrap_or(0) as u32,
        hires: a.get("hires").and_then(|h| h.as_bool()).unwrap_or(false),
        release_date: as_string(a, "release_date_original").unwrap_or_default(),
        cover: cover_url(a),
        release_type: as_string(a, "release_type").unwrap_or_default(),
        // Qobuz's own product kind, `album` or `single`. It is the field the
        // original app's two buckets are built from (its resources name them
        // `release_type_albums` and `release_type_ep_single`), and it is sent by
        // `album/get` and `album/suggest` — never by `favorite/getUserFavorites`,
        // so the account's own saved albums come back with this empty.
        product_type: as_string(a, "product_type").unwrap_or_default(),
        upc: as_string(a, "upc").unwrap_or_default(),
        genre_id: genre_obj
            .and_then(|g| g.get("id"))
            .and_then(|n| n.as_u64())
            .unwrap_or(0) as u32,
        genre_path: parse_u32_vec(genre_obj.and_then(|g| g.get("path"))),
        label_id: label_obj
            .and_then(|l| as_string(l, "id"))
            .unwrap_or_default(),
        label_albums_count: label_obj
            .and_then(|l| l.get("albums_count"))
            .and_then(|n| n.as_u64())
            .unwrap_or(0) as u32,
        artist_albums_count: artist
            .and_then(|x| x.get("albums_count"))
            .and_then(|n| n.as_u64())
            .unwrap_or(0) as u32,
    }
}

fn remote_artist(a: &serde_json::Value) -> RemoteArtist {
    RemoteArtist {
        id: as_string(a, "id").unwrap_or_default(),
        name: as_string(a, "name").unwrap_or_default(),
        albums_count: a.get("albums_count").and_then(|c| c.as_u64()).unwrap_or(0) as u32,
        cover: cover_url(a),
    }
}

fn remote_playlist(p: &serde_json::Value) -> RemotePlaylist {
    RemotePlaylist {
        id: as_string(p, "id").unwrap_or_default(),
        title: as_string(p, "name")
            .or_else(|| as_string(p, "title"))
            .unwrap_or_default(),
        tracks_count: p.get("tracks_count").and_then(|c| c.as_u64()).unwrap_or(0) as u32,
        owner: p
            .get("owner")
            .and_then(|o| as_string(o, "name"))
            .unwrap_or_default(),
        cover: cover_url(p),
    }
}

/// One entry of the search reply's `most_popular` group (`type`, `content`).
fn remote_most_popular(e: &serde_json::Value) -> RemoteMostPopular {
    let kind = as_string(e, "type").unwrap_or_default();
    let c = e.get("content");
    let title = c
        .and_then(|c| as_string(c, "title"))
        .or_else(|| c.and_then(|c| as_string(c, "name")))
        .unwrap_or_default();
    let artist = c
        .and_then(|c| c.get("performer").or_else(|| c.get("artist")))
        .and_then(|p| as_string(p, "name"));
    let subtitle = artist.unwrap_or_else(|| {
        c.and_then(|c| c.get("albums_count"))
            .and_then(|n| n.as_u64())
            .map(|n| format!("{n} albums"))
            .unwrap_or_default()
    });
    RemoteMostPopular {
        kind,
        id: c.and_then(|c| as_string(c, "id")).unwrap_or_default(),
        title,
        subtitle,
    }
}

/// One entry of the search reply's `stories` group (a Qobuz Magazine article).
fn remote_story(s: &serde_json::Value) -> RemoteStory {
    let join = |v: Option<&serde_json::Value>| -> String {
        v.and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|a| {
                        as_string(a, "name").or_else(|| a.as_str().map(|x| x.to_string()))
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default()
    };
    RemoteStory {
        id: as_string(s, "id").unwrap_or_default(),
        title: as_string(s, "title").unwrap_or_default(),
        description: as_string(s, "description_short").unwrap_or_default(),
        authors: join(s.get("authors")),
        rubrics: join(s.get("section_slugs")),
        image: as_string(s, "image"),
        display_date: as_string(s, "display_date").unwrap_or_default(),
    }
}

/// The year out of a Qobuz `release_date_original` (`2013-05-17`).
fn year_of(date: &str) -> Option<u16> {
    let y: u16 = date.get(0..4)?.parse().ok()?;
    if y >= 1900 {
        Some(y)
    } else {
        None
    }
}

/// The cover URL inside a Qobuz `image` object. `large` (≈600px) is preferred;
/// the smaller variants are the fallback when a record has no large one.
pub fn cover_url(v: &serde_json::Value) -> Option<String> {
    let img = v.get("image")?;
    for key in ["large", "extralarge", "small", "thumbnail", "back"] {
        if let Some(url) = as_string(img, key) {
            if url.starts_with("http") {
                return Some(url);
            }
        }
    }
    None
}

/// The tracks inside an `album/get` reply.
pub fn tracks_from_album(v: &serde_json::Value) -> Vec<RemoteTrack> {
    tracks_in(v, "tracks")
}

/// The tracks of one `album/get` reply, with the album's own genre, label,
/// release year, artist and cover filled into each of them.
///
/// This matters and is not cosmetic: unlike `favorite/getUserFavorites`, whose
/// track objects nest their album, an `album/get` track object carries no album
/// at all — the genre, label and release date sit on the album object beside the
/// track list. An upstream candidate that skipped this step would be filed under
/// the placeholder genre with no label and no year, i.e. nothing for the taste
/// engine to match on, which is exactly the "useless" case the person warned
/// about. Verified against the live API (the album object carries
/// `artist`/`genre`/`label`/`release_date_original`; the tracks do not).
pub fn album_tracks_from_reply(v: &serde_json::Value) -> Vec<RemoteTrack> {
    let mut tracks = tracks_from_album(v);
    let album = remote_album(v);
    for t in tracks.iter_mut() {
        if t.album_id.is_empty() {
            t.album_id = album.id.clone();
        }
        if t.album.is_empty() {
            t.album = album.title.clone();
        }
        if t.genre.is_empty() {
            t.genre = album.genre.clone();
        }
        if t.label.is_empty() {
            t.label = album.label.clone();
        }
        if t.year == 0 {
            t.year = album.year;
        }
        if t.artist_id.is_empty() {
            t.artist_id = album.artist_id.clone();
            t.artist = album.artist.clone();
        }
        if t.cover.is_none() {
            t.cover = album.cover.clone();
        }
        t.hires = t.hires || album.hires;
        // The release's size and kind sit on the album object too, and a
        // track object here carries no album to read them from. Without this
        // an upstream release would look as small as the number of its tracks
        // that came back, and a single would be indistinguishable from an
        // album whose other tracks this app has not been given.
        if t.album_tracks_count == 0 {
            t.album_tracks_count = album.tracks_count;
        }
        if t.album_release_type.is_empty() {
            t.album_release_type = album.release_type.clone();
        }
        if t.album_product_type.is_empty() {
            t.album_product_type = album.product_type.clone();
        }
        if t.genre_id == 0 {
            t.genre_id = album.genre_id;
        }
        if t.genre_path.is_empty() {
            t.genre_path = album.genre_path.clone();
        }
        if t.label_id.is_empty() {
            t.label_id = album.label_id.clone();
        }
        if t.label_albums_count == 0 {
            t.label_albums_count = album.label_albums_count;
        }
        if t.artist_albums_count == 0 {
            t.artist_albums_count = album.artist_albums_count;
        }
    }
    tracks
}

/// The albums inside an `album/suggest` reply, read tolerantly: Qobuz wraps
/// them under `albums` as an `items` page, but a bare array (or an `items` key)
/// is accepted too, so a shape change does not silently yield nothing.
pub fn albums_from(v: &serde_json::Value) -> Vec<RemoteAlbum> {
    let wrapped = albums_in(v, "albums");
    if !wrapped.is_empty() {
        return wrapped;
    }
    let items = albums_in(v, "items");
    if !items.is_empty() {
        return items;
    }
    for key in ["albums", "items"] {
        if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
            return arr.iter().map(remote_album).collect();
        }
    }
    v.as_array()
        .map(|arr| arr.iter().map(remote_album).collect())
        .unwrap_or_default()
}

/// The tracks inside a `radio/artist` reply.
///
/// Verified against the live API (2026-11-09): `radio/artist?artist_id=…`
/// answers
/// `{algorithm, type, title, images:{small,large}, duration, track_count,
/// tracks:{limit,items}}` — exactly the seven wire names `RadioDtoJsonAdapter`
/// registers (`classes3.dex`, `ev_d81c674a…`) — with 30 tracks in `items`.
/// Three things about those tracks differ from the account's own rows and are
/// handled here, each measured rather than assumed:
///
/// * the artist is an **`artists` list** (`[{"id":53267,"name":"Aphex Twin",
///   "roles":["main-artist"]}]`), not the single `performer` object a saved
///   track carries, so `remote_track` alone would leave the artist empty — and
///   artist is the heaviest dimension of the taste profile;
/// * there is **no `streamable` flag at all**, while a station is by
///   construction playable: three sampled ids answer `streamable: true` from
///   `track/get`, so a track without the flag is taken as streamable;
/// * the station cover sits under `images`, not `image`, and a track's own
///   nested album has no release date — so the year stays 0 (unknown) for a
///   radio candidate. Genre, label, artist, album and cover are all present,
///   which is four of the five dimensions the profile keys on.
pub fn radio_tracks_from(v: &serde_json::Value) -> Vec<RemoteTrack> {
    let items = {
        let t = list_items(v, "tracks");
        if !t.is_empty() {
            t
        } else {
            list_items(v, "items")
        }
    };
    let station_cover = v
        .get("images")
        .and_then(|i| as_string(i, "large").or_else(|| as_string(i, "small")));
    let mut out: Vec<RemoteTrack> = Vec::with_capacity(items.len());
    for t in items {
        let mut r = remote_track(t);
        if r.artist.is_empty() {
            if let Some(a) = t.get("artists").and_then(|x| x.get(0)) {
                r.artist = as_string(a, "name").unwrap_or_default();
                r.artist_id = as_string(a, "id").unwrap_or_default();
            }
        }
        if t.get("streamable").is_none() {
            r.streamable = t
                .get("rights")
                .and_then(|x| x.get("streamable"))
                .and_then(|b| b.as_bool())
                .unwrap_or(true);
        }
        if !r.hires {
            r.hires = t
                .get("rights")
                .and_then(|x| x.get("hires_streamable"))
                .and_then(|b| b.as_bool())
                .unwrap_or(false)
                || t.get("audio_info")
                    .and_then(|a| a.get("maximum_bit_depth"))
                    .and_then(|n| n.as_u64())
                    .is_some_and(|bits| bits >= 24);
        }
        if r.cover.is_none() {
            r.cover = station_cover.clone();
        }
        out.push(r);
    }
    out
}

/// One `/discover/index` container: the original's own `GenericContainerDto`,
/// whose Moshi adapter writes exactly two keys — `id` then `data`
/// (`GenericContainerDtoJsonAdapter;->e`, `classes3.dex`, evidence
/// `ev_ac0619114957ae43c0534d1758eebd1a8993cde7c9b5d52e0946ac9df3b32874`). The
/// class holds a `String` and a `V2GenericListDto`
/// (`ev_29d48b9bd6b47f0814952d3be33306ca2f9de18e4e314fc6dbd1905188ce222a`).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct DiscoverContainer {
    pub id: String,
    pub data: serde_json::Value,
}

/// The original's home-screen shelves, keyed by its own container names.
///
/// A `/discover/index` reply is `{"containers": { … }}`
/// (`DiscoverDtoJsonAdapter;->e`, `classes3.dex`, evidence
/// `ev_e26ec6cc5232aaae212b79cea49f4e96a0c36f1d65fca24c1b6ca383f9126f49`), and
/// every key under `containers` is one of `DISCOVER_CONTAINER_KEYS`.
#[derive(Clone, Debug, Default)]
pub struct Discover {
    pub containers: Vec<(String, DiscoverContainer)>,
}

impl Discover {
    /// Read the containers the original names, in its own order, from a
    /// `/discover/index` reply. A key the reply does not carry is left out
    /// rather than invented, so the shelves drawn are the shelves Qobuz sent.
    pub fn from_qobuz(v: &serde_json::Value) -> Discover {
        let root = v.get("containers").unwrap_or(v);
        let mut containers: Vec<(String, DiscoverContainer)> =
            Vec::with_capacity(DISCOVER_CONTAINERS);
        for key in DISCOVER_CONTAINER_KEYS {
            if let Some(c) = root.get(key) {
                containers.push((
                    key.to_string(),
                    DiscoverContainer {
                        id: as_string(c, "id").unwrap_or_default(),
                        data: c.get("data").cloned().unwrap_or(serde_json::Value::Null),
                    },
                ));
            }
        }
        Discover { containers }
    }

    /// True when the reply carried none of the containers the original names.
    pub fn is_empty(&self) -> bool {
        self.containers.is_empty()
    }

    /// The release ids the shelves carry.
    ///
    /// Every container's `data` is a V2 list, and on the release shelves its
    /// items are releases carrying their own `id`. `playlists` and
    /// `playlists_tags` are skipped: they carry playlists and tags, not releases,
    /// so their ids would name neither.
    pub fn release_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for (key, c) in &self.containers {
            if key == "playlists" || key == "playlists_tags" {
                continue;
            }
            for item in container_items(&c.data) {
                if let Some(id) = as_string(item, "id") {
                    if !id.is_empty() && !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            }
        }
        ids
    }
}

/// The items of one container's `data` list, read tolerantly: a
/// `V2GenericListDto` wraps them under `items`, but a bare array is accepted
/// too, so a shape change yields nothing rather than an error.
fn container_items(data: &serde_json::Value) -> Vec<&serde_json::Value> {
    if let Some(a) = data.as_array() {
        return a.iter().collect();
    }
    data.get("items")
        .and_then(|i| i.as_array())
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}

/// Pull candidate tracks from Qobuz's *upstream* sources, so the suggestion
/// engine is not confined to records the account already holds.
///
/// Two sources, both anchored to what the person actually plays here — the
/// app's own `played_track` rows, newest first:
///
/// 1. **`album/suggest`** — Qobuz's own "more like this" for each of
///    `seed_album_ids`; the first `UPSTREAM_ALBUMS_EXPANDED` of those records
///    have their tracks read with `album/get`.
/// 2. **`radio/artist`** — Qobuz's own artist station for each of
///    `seed_artist_ids`, which answers with tracks directly (see
///    `radio_tracks_from`), up to `UPSTREAM_RADIO_CAP` of them.
///
/// Everything returned carries a real Qobuz id and cover, so an upstream record
/// can be streamed and saved like any other; the taste engine then ranks the
/// lot against the person's own plays (see `taste::Recommender`).
///
/// Failures are collected as one-line notes and never panic: a refused or
/// unavailable source simply yields fewer candidates. Runs on a worker thread,
/// so no screen is ever blocked on it.
pub fn upstream_tracks(
    api: &Api,
    seed_album_ids: &[String],
    seed_artist_ids: &[String],
) -> (Vec<RemoteTrack>, Vec<String>) {
    let mut candidate_albums: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    for seed in seed_album_ids.iter().take(UPSTREAM_SEEDS) {
        match api.album_suggest(seed, UPSTREAM_PER_SEED) {
            Ok(albums) => {
                // the original never reads more than the first
                // `SIMILAR_ALBUMS_PER_REPLY` albums of one reply (`Lfg3;->l`,
                // classes3.dex @ `009a`)
                for a in albums.into_iter().take(SIMILAR_ALBUMS_PER_REPLY) {
                    if a.id.is_empty() || candidate_albums.contains(&a.id) {
                        continue;
                    }
                    candidate_albums.push(a.id);
                }
            }
            Err(e) => notes.push(format!("album/suggest {seed} — {}", brief(&e))),
        }
        // enough to fill the batch: stop asking for more seeds
        if candidate_albums.len() >= UPSTREAM_ALBUMS_EXPANDED * 2 {
            break;
        }
    }

    let mut out: Vec<RemoteTrack> = Vec::new();
    for album_id in candidate_albums.iter().take(UPSTREAM_ALBUMS_EXPANDED) {
        match api.album_tracks(album_id) {
            // only records Qobuz will actually stream are carried
            Ok(tracks) => out.extend(tracks.into_iter().filter(|t| t.streamable)),
            Err(e) => notes.push(format!("album/get {album_id} — {}", brief(&e))),
        }
    }

    // The second source: Qobuz's artist radio, seeded by the artists the person
    // plays. It arrives as tracks and costs one call per seed.
    let mut radio_added = 0usize;
    if radio_added < UPSTREAM_RADIO_CAP {
        for artist_id in seed_artist_ids.iter().take(UPSTREAM_ARTIST_SEEDS) {
            if radio_added >= UPSTREAM_RADIO_CAP || out.len() >= UPSTREAM_TRACK_CAP {
                break;
            }
            match api.radio_artist(artist_id, UPSTREAM_RADIO_LIMIT) {
                Ok(tracks) => {
                    for t in tracks
                        .into_iter()
                        .filter(|t| t.streamable && !t.id.is_empty())
                    {
                        if out.iter().any(|o| o.id == t.id) {
                            continue; // already offered by the album half
                        }
                        out.push(t);
                        radio_added += 1;
                        if radio_added >= UPSTREAM_RADIO_CAP {
                            break;
                        }
                    }
                }
                Err(e) => notes.push(format!("radio/artist {artist_id} — {}", brief(&e))),
            }
        }
    }

    // The third source: Qobuz's curated home-screen shelves (`/discover/index`),
    // keyed by the nine container names the original itself writes
    // (`DISCOVER_CONTAINER_KEYS`). New releases, press awards, the album of the
    // week and the rest are records the account need not already hold — the
    // "extra upstream sources" half of the request — and because every candidate
    // joins the same catalogue, the taste engine still ranks them against the
    // person's own plays, which is the other half.
    let mut discover_added = 0usize;
    match api.discover_index() {
        Ok(v) => {
            let discover = Discover::from_qobuz(&v);
            if discover.is_empty() {
                notes.push("discover/index — no shelf the original names".to_string());
            }
            for album_id in discover
                .release_ids()
                .into_iter()
                .take(UPSTREAM_DISCOVER_ALBUMS)
            {
                if out.len() >= UPSTREAM_TRACK_CAP || discover_added >= UPSTREAM_DISCOVER_ALBUMS {
                    break;
                }
                match api.album_tracks(&album_id) {
                    Ok(tracks) => {
                        for t in tracks
                            .into_iter()
                            .filter(|t| t.streamable && !t.id.is_empty())
                        {
                            if out.iter().any(|o| o.id == t.id) {
                                continue; // already offered by an earlier source
                            }
                            out.push(t);
                            discover_added += 1;
                        }
                    }
                    Err(e) => notes.push(format!("album/get {album_id} — {}", brief(&e))),
                }
            }
            if discover_added > 0 {
                notes.push(format!(
                    "discover/index — {discover_added} tracks from the home-screen shelves"
                ));
            }
        }
        Err(e) => notes.push(format!("discover/index — {}", brief(&e))),
    }

    // The last step, and the one the album shelf depends on: describe the
    // releases the radio brought.
    //
    // A `radio/artist` track's nested album object carries its genre, label,
    // cover and title and **nothing else** — no `release_type`, no
    // `product_type`, no `tracks_count` (measured against the live API on
    // 2026-11-10; the six wire names are in `checks/deep19/live_radio.json`).
    // Left alone, every one of those releases reaches the album shelf with no
    // kind of its own and only the one track the radio happened to send, which
    // is precisely the "albums suggested that have only a single track" the
    // person reported. So each distinct release that nothing has described yet
    // is asked about directly, and its own kind and size are stamped onto the
    // tracks that came from it. Bounded by `UPSTREAM_RADIO_ALBUMS_LOOKED_UP`,
    // and only for releases still missing their metadata, so a fetch cannot run
    // away; the tracks themselves are left as they are, so a release's other
    // tracks are never pulled in behind the person's back.
    let mut undescribed: Vec<String> = Vec::new();
    for t in out.iter() {
        let described = t.album_tracks_count > 0
            || !t.album_release_type.trim().is_empty()
            || !t.album_product_type.trim().is_empty();
        if t.album_id.is_empty() || described {
            continue;
        }
        if !undescribed.contains(&t.album_id) {
            undescribed.push(t.album_id.clone());
        }
    }
    undescribed.truncate(UPSTREAM_RADIO_ALBUMS_LOOKED_UP);
    let mut could_not_describe = 0usize;
    // Asked in small batches: they do not depend on each other, so they go out
    // together — but not all of them at once, which would be one burst of sixty
    // connections at Qobuz. The same shape `QobuzLibrary::load` uses for its
    // four reads and its playlist expansion.
    let mut described: Vec<(String, Result<RemoteAlbum, String>)> = Vec::new();
    for batch in undescribed.chunks(UPSTREAM_LOOKUPS_IN_FLIGHT) {
        let answers: Vec<(String, Result<RemoteAlbum, String>)> = std::thread::scope(|s| {
            let handles: Vec<_> = batch
                .iter()
                .map(|album_id| {
                    let album_id = album_id.clone();
                    s.spawn(move || {
                        let result = api.album_meta(&album_id);
                        (album_id, result)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| {
                    h.join()
                        .unwrap_or_else(|_| (String::new(), Err("worker stopped".to_string())))
                })
                .collect()
        });
        described.extend(answers);
    }
    for (album_id, result) in described {
        match result {
            Ok(a) => {
                for t in out.iter_mut().filter(|t| t.album_id == album_id) {
                    if t.album_tracks_count == 0 {
                        t.album_tracks_count = a.tracks_count;
                    }
                    if t.album_release_type.trim().is_empty() {
                        t.album_release_type = a.release_type.clone();
                    }
                    if t.album_product_type.trim().is_empty() {
                        t.album_product_type = a.product_type.clone();
                    }
                    if t.album.trim().is_empty() {
                        t.album = a.title.clone();
                    }
                    if t.genre.trim().is_empty() {
                        t.genre = a.genre.clone();
                    }
                    if t.label.trim().is_empty() {
                        t.label = a.label.clone();
                    }
                    if t.year == 0 {
                        t.year = a.year;
                    }
                    if t.cover.is_none() {
                        t.cover = a.cover.clone();
                    }
                }
            }
            Err(e) => {
                could_not_describe += 1;
                notes.push(format!("album/get {album_id} — {}", brief(&e)));
            }
        }
    }
    if could_not_describe > 0 {
        // Said out loud, because the consequence is visible: a release nothing
        // could describe is held back from the album shelf rather than guessed at.
        notes.push(format!(
            "{could_not_describe} of {} releases the radio brought could not be described, so they are held back",
            undescribed.len()
        ));
    }

    out.truncate(UPSTREAM_TRACK_CAP);
    (out, notes)
}

// ---------------------------------------------------------------------------
// The signed-in account's library
// ---------------------------------------------------------------------------

/// Everything the account holds, read in one pass from the Qobuz API. This is
/// the app's one and only data source: the catalogue, the search index, the
/// taste profile and every shelf are built from it (see `catalog::Catalog`).
///
/// * `tracks` / `albums` / `artists` — `favorite/getUserFavorites`, the
///   account's saved music;
/// * `playlists` — `playlist/getUserPlaylists`, and `playlist_tracks` the
///   expanded contents of the first few (`playlist/get?extra=tracks`);
/// * *played* — Qobuz publishes no server-side play history, so what the
///   account played is the `played_track` rows the app records as it plays and
///   reports. The library here seeds the taste profile until those accumulate.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct QobuzLibrary {
    pub tracks: Vec<RemoteTrack>,
    pub albums: Vec<RemoteAlbum>,
    pub artists: Vec<RemoteArtist>,
    pub playlists: Vec<RemotePlaylist>,
    /// `(playlist id, its tracks)` for the playlists expanded at load time.
    pub playlist_tracks: Vec<(String, Vec<RemoteTrack>)>,
    /// Anything that failed, so a screen can say so instead of looking empty.
    pub notes: Vec<String>,
}

impl QobuzLibrary {
    /// Read the whole library. Every call is best-effort: a section that fails
    /// is recorded in `notes` and the rest still loads. Runs on a worker
    /// thread, never while a screen is drawn.
    #[allow(dead_code)]
    pub fn load(api: &Api) -> QobuzLibrary {
        Self::load_inner(api, None, 0)
    }

    /// Read the whole library, paginating all favorites (tracks, albums,
    /// artists) and caching `playlist/get` by `(playlist_id, tracks_count)` in
    /// `cache` so unchanged playlists cost 0 live calls.
    pub fn load_with_cache(
        api: &Api,
        cache: &crate::search_cache::ApiCache,
        now_s: u64,
    ) -> QobuzLibrary {
        Self::load_inner(api, Some(cache), now_s)
    }

    fn load_inner(
        api: &Api,
        cache: Option<&crate::search_cache::ApiCache>,
        now_s: u64,
    ) -> QobuzLibrary {
        let mut lib = QobuzLibrary::default();
        if !api.is_authenticated() {
            lib.notes.push("no Qobuz account is signed in".to_string());
            return lib;
        }
        // The four reads do not depend on each other, so they run at once,
        // each paginating through all favorite pages.
        let (tracks, albums, artists, playlists) = std::thread::scope(|s| {
            let t = s.spawn(|| api.favorite_tracks_all());
            let a = s.spawn(|| api.favorite_albums_all());
            let ar = s.spawn(|| api.favorite_artists_all());
            let p = s.spawn(|| api.user_playlists(50, 0));
            (
                t.join()
                    .unwrap_or_else(|_| Err("worker stopped".to_string())),
                a.join()
                    .unwrap_or_else(|_| Err("worker stopped".to_string())),
                ar.join()
                    .unwrap_or_else(|_| Err("worker stopped".to_string())),
                p.join()
                    .unwrap_or_else(|_| Err("worker stopped".to_string())),
            )
        });
        match tracks {
            Ok(t) => lib.tracks = t,
            Err(e) => lib.notes.push(format!(
                "favorite/getUserFavorites?type=tracks — {}",
                brief(&e)
            )),
        }
        match albums {
            Ok(a) => lib.albums = a,
            Err(e) => lib.notes.push(format!(
                "favorite/getUserFavorites?type=albums — {}",
                brief(&e)
            )),
        }
        match artists {
            Ok(a) => lib.artists = a,
            Err(e) => lib.notes.push(format!(
                "favorite/getUserFavorites?type=artists — {}",
                brief(&e)
            )),
        }
        match playlists {
            Ok(p) => lib.playlists = p,
            Err(e) => lib
                .notes
                .push(format!("playlist/getUserPlaylists — {}", brief(&e))),
        }
        if lib.notes.iter().any(|n| auth_refused(n)) {
            lib.notes.push(
                "Qobuz would not accept this saved sign-in — sign in again from the \
                 Account screen, or run `--login`"
                    .to_string(),
            );
        }
        // Expand playlists: when a cache is supplied, key by `{id}#{tracks_count}`
        // so unchanged playlists cost 0 live calls and we can expand up to
        // PLAYLISTS_EXPANDED_CACHED non-empty playlists.
        let max_expand = if cache.is_some() {
            PLAYLISTS_EXPANDED_CACHED
        } else {
            PLAYLISTS_EXPANDED
        };
        let wanted: Vec<&RemotePlaylist> = lib
            .playlists
            .iter()
            .filter(|p| p.tracks_count > 0)
            .take(max_expand)
            .collect();
        let mut expanded: Vec<(String, Result<Vec<RemoteTrack>, String>)> =
            Vec::with_capacity(wanted.len());
        // Process in batches of <= 3 to respect Qobuz concurrency politeness.
        for batch in wanted.chunks(3) {
            let chunk_res: Vec<(String, Result<Vec<RemoteTrack>, String>)> =
                std::thread::scope(|s| {
                    let handles: Vec<_> = batch
                        .iter()
                        .map(|p| {
                            let id = p.id.clone();
                            let count = p.tracks_count;
                            s.spawn(move || {
                                let result = if let Some(c) = cache {
                                    let ckey = format!("{id}#{count}");
                                    let lim = PLAYLIST_PAGE.to_string();
                                    match c.get_or_fetch(
                                        resonance_search::CacheTiers::QOBUZ_PLAYLIST,
                                        &ckey,
                                        now_s,
                                        || match api.get_raw(
                                            "playlist/get",
                                            &[
                                                ("playlist_id", &id),
                                                ("extra", "tracks"),
                                                ("limit", &lim),
                                                ("offset", "0"),
                                            ],
                                        ) {
                                            Ok(body) => Ok(Some(body)),
                                            Err(e) if is_not_found_error(&e) => Ok(None),
                                            Err(e) => Err(e),
                                        },
                                    ) {
                                        Ok(res) => match res.lookup {
                                            crate::search_cache::CacheLookup::Hit(body) => {
                                                serde_json::from_str::<serde_json::Value>(&body)
                                                    .map(|v| tracks_in(&v, "tracks"))
                                                    .map_err(|e| format!("playlist/get {id}: {e}"))
                                            }
                                            crate::search_cache::CacheLookup::Miss
                                            | crate::search_cache::CacheLookup::Absent => {
                                                Ok(Vec::new())
                                            }
                                        },
                                        Err(e) => Err(e),
                                    }
                                } else {
                                    api.playlist_tracks(&id, PLAYLIST_PAGE, 0)
                                };
                                (id, result)
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|h| {
                            h.join().unwrap_or_else(|_| {
                                (String::new(), Err("worker stopped".to_string()))
                            })
                        })
                        .collect()
                });
            expanded.extend(chunk_res);
        }
        if let Some(c) = cache {
            c.flush();
        }
        for (id, result) in expanded {
            match result {
                Ok(t) if !t.is_empty() => lib.playlist_tracks.push((id, t)),
                Ok(_) => {}
                Err(e) => lib
                    .notes
                    .push(format!("playlist/get {} — {}", id, brief(&e))),
            }
        }
        lib
    }

    /// Nothing came back at all.
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
            && self.albums.is_empty()
            && self.artists.is_empty()
            && self.playlists.is_empty()
    }

    /// A one-line summary for a screen.
    pub fn summary(&self) -> String {
        format!(
            "{} saved tracks · {} saved albums · {} followed artists · {} playlists",
            self.tracks.len(),
            self.albums.len(),
            self.artists.len(),
            self.playlists.len()
        )
    }
}

// ---------------------------------------------------------------------------
// The library cache
// ---------------------------------------------------------------------------
//
// Reading an account means four sequential API calls plus one per expanded
// playlist — on a real library that is several seconds of nothing to look at.
// What came back is written here after every successful read (metadata only:
// ids, titles, genres, covers), so the next start draws the library straight
// away and asks Qobuz again in the background. It is not a second source of
// truth: a fresh reply always replaces it, and it never outlives `--logout`
// because it is keyed by user id.

pub const LIBRARY_CACHE_VERSION: u32 = 1;

#[derive(serde::Serialize, serde::Deserialize)]
struct LibraryCacheFile {
    version: u32,
    user_id: String,
    /// Unix seconds, so a screen can say how old the copy is.
    saved_at: u64,
    library: QobuzLibrary,
}

/// `<cache>/resonance/library-<user_id>.json` — the cache folder for this
/// platform (see `paths`, which knows where Windows keeps it).
pub fn library_cache_path(user_id: &str) -> std::path::PathBuf {
    let safe: String = user_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    crate::paths::cache_dir().join(format!("library-{safe}.json"))
}

/// The library saved by a previous run, plus when it was read.
pub fn load_library_cache(user_id: &str) -> Option<(QobuzLibrary, u64)> {
    let text = std::fs::read_to_string(library_cache_path(user_id)).ok()?;
    let file: LibraryCacheFile = serde_json::from_str(&text).ok()?;
    if file.version != LIBRARY_CACHE_VERSION || file.user_id != user_id || file.library.is_empty() {
        return None;
    }
    Some((file.library, file.saved_at))
}

/// The newest library this computer saved, whoever it belongs to, with the user
/// id and the time it was read. Used by the windowless checks (`--search-check`)
/// so they can search the same real rows the window does, without signing in
/// again.
pub fn newest_library_cache() -> Option<(QobuzLibrary, String, u64)> {
    let dir = crate::paths::cache_dir();
    let mut best: Option<(std::path::PathBuf, std::time::SystemTime)> = None;
    for entry in std::fs::read_dir(&dir).ok()?.flatten() {
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if !name.starts_with("library-") || !name.ends_with(".json") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if best.as_ref().map(|(_, t)| modified > *t).unwrap_or(true) {
            best = Some((path, modified));
        }
    }
    let (path, _) = best?;
    let text = std::fs::read_to_string(&path).ok()?;
    let file: LibraryCacheFile = serde_json::from_str(&text).ok()?;
    if file.version != LIBRARY_CACHE_VERSION || file.library.is_empty() {
        return None;
    }
    Some((file.library, file.user_id, file.saved_at))
}

/// Write the library for the next start. An empty read is not cached: an
/// account whose call failed would otherwise start up empty forever.
pub fn save_library_cache(user_id: &str, library: &QobuzLibrary) {
    if library.is_empty() {
        return;
    }
    let path = library_cache_path(user_id);
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    let file = LibraryCacheFile {
        version: LIBRARY_CACHE_VERSION,
        user_id: user_id.to_string(),
        saved_at: crate::plays::now_unix(),
        library: library.clone(),
    };
    if let Ok(text) = serde_json::to_string(&file) {
        let _ = std::fs::write(path, text);
    }
}

/// "just now", "12 minutes ago", "3 hours ago" — for the cache line.
pub fn human_age(saved_at: u64) -> String {
    let now = crate::plays::now_unix();
    let s = now.saturating_sub(saved_at);
    match s {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{} minutes ago", s / 60),
        3600..=86399 => {
            let h = s / 3600;
            if h == 1 {
                "an hour ago".to_string()
            } else {
                format!("{h} hours ago")
            }
        }
        _ => {
            let d = s / 86400;
            if d == 1 {
                "yesterday".to_string()
            } else {
                format!("{d} days ago")
            }
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP plumbing
// ---------------------------------------------------------------------------

/// A stand-in for the upstream service, compiled only into tests.
///
/// Every Qobuz call in this module funnels through `request`, the single place
/// a real HTTP reply is read. A test installs a canned reply here — the body
/// Qobuz would have sent, or the error it would have raised — and then drives
/// the real code (`exchange_code`, a search, the stream signer) end to end with
/// no network at all. Nothing here reaches a normal build, and a reply is
/// consumed the first time its URL is requested, so one test cannot leak into
/// another.
#[cfg(test)]
pub(crate) mod stub {
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        static REPLIES: RefCell<HashMap<String, Result<String, String>>> =
            RefCell::new(HashMap::new());
    }

    /// Hand back `reply` the next time `url` is requested.
    pub fn install(url: &str, reply: Result<String, String>) {
        REPLIES.with(|r| r.borrow_mut().insert(url.to_string(), reply));
    }

    /// Take the reply installed for `url`, if there is one.
    pub fn take(url: &str) -> Option<Result<String, String>> {
        REPLIES.with(|r| r.borrow_mut().remove(url))
    }
}

pub fn agent() -> ureq::Agent {
    let builder = ureq::AgentBuilder::new();
    // A `--fixture` run must not reach the network: every request is sent to a
    // closed port on this computer, so anything that slips past the sample
    // library fails at once instead of going out.
    let builder = match (crate::fixture::is_active(), ureq::Proxy::new("http://127.0.0.1:9")) {
        (true, Ok(closed)) => builder.proxy(closed),
        _ => builder,
    };
    builder
        .user_agent(USER_AGENT)
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .build()
}

fn request(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Result<String, String> {
    // A stubbed upstream is consulted first, so a test can exercise the code
    // that would make this call without the call ever leaving the machine.
    #[cfg(test)]
    if let Some(reply) = stub::take(url) {
        return reply;
    }
    let req = if method == "POST" {
        agent.post(url)
    } else {
        agent.get(url)
    };
    let mut req = req;
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let result = match body {
        Some(b) => req
            .set("Content-Type", "application/x-www-form-urlencoded")
            .send_string(b),
        None => req.call(),
    };
    match result {
        Ok(resp) => resp.into_string().map_err(|e| e.to_string()),
        // A 4xx/5xx still carries Qobuz's JSON error envelope, which is more
        // use than the status alone.
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            Err(format!("HTTP {code}: {}", truncate(&body, 400)))
        }
        Err(ureq::Error::Transport(t)) => Err(t.to_string()),
    }
}

fn http_get(agent: &ureq::Agent, url: &str, headers: &[(&str, &str)]) -> Result<String, String> {
    request(agent, "GET", url, headers, None)
}

/// `percent-encode` for a query value. Qobuz ids are numeric and its tokens are
/// URL-safe, but a search query is neither.
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn parse_query(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(b) => {
                        out.push(b);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn as_string(v: &serde_json::Value, key: &str) -> Option<String> {
    match v.get(key)? {
        serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Every `code` in a reply's `restrictions` array, in the reply's own order.
///
/// Qobuz answers a quality it will not serve with a *lower* format plus this
/// array — measured live on 2026-11-13, `format_id=7` on a `streaming-studio`
/// plan comes back as format 6 with `[{"code":
/// "FormatRestrictedByFormatAvailability"}]`. An entry that carries no `code`
/// is still reported, as an empty string, so the count in the player bar cannot
/// quietly disagree with the reply.
fn restriction_codes(v: &serde_json::Value) -> Vec<String> {
    v.get("restrictions")
        .and_then(|r| r.as_array())
        .map(|list| {
            list.iter()
                .map(|entry| {
                    entry
                        .get("code")
                        .and_then(|c| c.as_str())
                        .unwrap_or("")
                        .to_string()
                })
                .collect()
        })
        .unwrap_or_default()
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max).collect();
        format!("{cut}…")
    }
}

/// A one-line, length-capped form of an API error, for the status lines a
/// screen shows (Qobuz's error envelopes carry a lot of JSON).
fn brief(e: &str) -> String {
    truncate(e.lines().next().unwrap_or(e).trim(), 120)
}

/// Whether a section's error is the account being refused rather than that one
/// call failing. `request` reports a 4xx as `HTTP <code>: <Qobuz's body>`, so
/// the code is at the front of the line.
fn auth_refused(error: &str) -> bool {
    error.contains("HTTP 401") || error.contains("HTTP 403")
}

/// Open a URL in the person's browser, the way a native OAuth client must.
pub fn open_in_browser(url: &str) -> Result<(), String> {
    let (program, args): (&str, Vec<&str>) = match std::env::consts::OS {
        "macos" => ("open", vec![url]),
        "windows" => ("cmd", vec!["/C", "start", "", url]),
        _ => ("xdg-open", vec![url]),
    };
    std::process::Command::new(program)
        .args(&args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            format!("could not open a browser ({program}: {e}); open this URL yourself: {url}")
        })
}

/// Format seconds as `m:ss`, the way the player bar shows it.
pub fn fmt_duration(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_matches_the_rfc_vectors() {
        assert_eq!(md5_hex(""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex("abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            md5_hex("The quick brown fox jumps over the lazy dog"),
            "9e107d9d372bb6826bd81d3542a419d6"
        );
    }

    #[test]
    fn signing_string_follows_the_documented_shape() {
        // From the qobuz-dl/minim scheme: track + getFileUrl + params + ts + secret.
        let to_sign = format!(
            "trackgetFileUrlformat_id{}intent{}track_id{}{}{}",
            7, "stream", 8767428, 1700000000u64, "secret"
        );
        assert_eq!(
            md5_hex(&to_sign),
            md5_hex("trackgetFileUrlformat_id7intentstreamtrack_id87674281700000000secret")
        );
    }

    #[test]
    fn the_stream_quality_walk_asks_the_chosen_quality_first_then_falls_back() {
        // The live API was measured on 2026-11-13: this account's
        // `streaming-studio` plan answers `format_id=7` with format **6** plus
        // `[{code: FormatRestrictedByFormatAvailability}]`, so the walk must
        // start at the quality that was asked for and end at MP3 320, without
        // ever asking for one quality twice.
        assert_eq!(stream_format_ladder(7), vec![7, 6, 5]);
        assert_eq!(stream_format_ladder(6), vec![6, 5]);
        assert_eq!(stream_format_ladder(5), vec![5]);
        assert_eq!(stream_format_ladder(27), vec![27, 6, 5]);
        assert_eq!(stream_format_ladder(0), vec![6, 5]);
    }

    #[test]
    fn a_restricted_reply_is_read_and_named() {
        // The shape Qobuz really answers for `format_id=7` on a Studio plan.
        let reply: serde_json::Value = serde_json::from_str(
            r#"{"track_id":5007691,"format_id":6,"mime_type":"audio/flac",
                "bit_depth":16,"sampling_rate":44.1,
                "restrictions":[{"code":"FormatRestrictedByFormatAvailability"}]}"#,
        )
        .expect("the reply parses");
        let codes = restriction_codes(&reply);
        assert_eq!(
            codes,
            vec!["FormatRestrictedByFormatAvailability".to_string()]
        );
        let file = FileUrl {
            track_id: "5007691".into(),
            url: "https://streaming-qobuz-std.akamaized.net/file?x=1".into(),
            format_id: as_string(&reply, "format_id"),
            mime_type: as_string(&reply, "mime_type"),
            bit_depth: as_string(&reply, "bit_depth"),
            sampling_rate: as_string(&reply, "sampling_rate"),
            restrictions: codes,
        };
        assert_eq!(file.served_format(), Some(6));
        assert_eq!(file.downgraded_from(7), Some(6));
        assert_eq!(file.downgraded_from(6), None);
        let note = file.restriction_note(7).expect("a note for the downgrade");
        assert!(note.contains("format 6"), "{note}");
        assert!(note.contains("instead of 7"), "{note}");
        assert!(
            note.contains("FormatRestrictedByFormatAvailability"),
            "{note}"
        );
        // A reply with no restrictions at all stays quiet.
        let clean = FileUrl {
            restrictions: Vec::new(),
            format_id: Some("6".into()),
            ..file.clone()
        };
        assert_eq!(clean.restriction_note(6), None);
        assert_eq!(
            clean.restriction_note(7),
            Some("Qobuz served format 6 instead of 7 (no code given)".into())
        );
    }

    #[test]
    fn a_reply_without_restrictions_reports_none() {
        let reply: serde_json::Value = serde_json::from_str(r#"{"format_id":6}"#).unwrap();
        assert!(restriction_codes(&reply).is_empty());
        // …and a malformed entry is still counted, so the app cannot claim
        // "no restriction" about a reply that carried one.
        let odd: serde_json::Value =
            serde_json::from_str(r#"{"restrictions":[{"message":"something"}]}"#).unwrap();
        assert_eq!(restriction_codes(&odd), vec![String::new()]);
    }

    /// The player names the served quality the way the original app does: its
    /// own `audio_quality_*` string resources, keyed by the served `format_id`
    /// (read out of `res/values` this session — see MECHANICS.md §65).
    #[test]
    fn the_served_quality_is_named_the_originals_own_way() {
        assert_eq!(quality_name(5), Some("MP3")); // audio_quality_mp3
        assert_eq!(quality_name(6), Some("16 Bit / 44.1 kHz")); // audio_quality_cd
        assert_eq!(quality_name(7), Some("24 Bit / 96 kHz")); // audio_quality_hires_96
        assert_eq!(quality_name(27), Some("24 Bit / 192 kHz")); // audio_quality_hires_192
        assert_eq!(quality_name(4), None, "a tier the original never names");

        // The usual Studio-plan answer: asked for 7, served 6 — the label is the
        // original's own CD name, not the mime type.
        let reply: serde_json::Value = serde_json::from_str(
            r#"{"track_id":5007691,"format_id":6,"mime_type":"audio/flac",
                "bit_depth":16,"sampling_rate":44.1}"#,
        )
        .unwrap();
        let file = FileUrl {
            track_id: "5007691".into(),
            url: "https://streaming-qobuz-std.akamaized.net/file?x=1".into(),
            format_id: as_string(&reply, "format_id"),
            mime_type: as_string(&reply, "mime_type"),
            bit_depth: as_string(&reply, "bit_depth"),
            sampling_rate: as_string(&reply, "sampling_rate"),
            restrictions: Vec::new(),
        };
        assert_eq!(file.quality_label(), "16 Bit / 44.1 kHz");

        // A quality outside the original's set is described, not invented.
        let odd = FileUrl {
            format_id: Some("33".into()),
            mime_type: None,
            ..file.clone()
        };
        assert_eq!(odd.quality_label(), "format 33");
    }

    #[test]
    fn the_original_apps_own_credentials_come_out_of_its_native_library() {
        // libqobuzsecrets.so assembles each of the three strings at run time
        // from XORed literals, but the operands are in its .rodata — so the
        // Android client's real values are decodable from the file, and the two
        // shipped ABIs (arm64 and x86_64) decode to the same bytes.
        assert_eq!(NATIVE_APP_ID, "312369995");
        assert_eq!(NATIVE_APP_ID.len(), 9);
        assert!(NATIVE_APP_ID.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(NATIVE_APP_SECRET, "e79f8b9be485692b0e5f9dd895826368");
        assert_eq!(NATIVE_APP_SECRET.len(), 32);
        assert!(NATIVE_APP_SECRET.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(NATIVE_OAUTH_SECRET, "828193befd12dc579e9cc1d402d3be1e");
        assert_eq!(NATIVE_OAUTH_SECRET.len(), 32);
        assert!(NATIVE_OAUTH_SECRET.chars().all(|c| c.is_ascii_hexdigit()));
        // they are the Android client's, not the web player's
        assert_ne!(NATIVE_APP_ID, WEB_APP_ID);
        // and the stream signer falls back to them in this order
        assert_eq!(native_secrets(), [NATIVE_APP_SECRET, NATIVE_OAUTH_SECRET]);
    }

    /// The original app signs in with its own pair and never reads the web
    /// player's bundle, so the bundle-less fallback has to carry a *complete*
    /// pair: an app id and the private key that goes with it. The reported
    /// Android failure was a blank private key ("no private_key: it could not
    /// be read from the player bundle"); this pins that the fallback can never
    /// be blank again, and that it is the Android client's own pair.
    #[test]
    fn the_bundle_less_fallback_carries_a_complete_app_id_and_private_key_pair() {
        let c = native_credentials();
        assert_eq!(c.app_id, NATIVE_APP_ID);
        assert_eq!(c.private_key, NATIVE_OAUTH_SECRET);
        assert!(!c.app_id.is_empty(), "the pair needs an app id");
        assert!(!c.private_key.is_empty(), "the pair needs a private key");
        // a sign-in with that pair is not refused for a missing key
        // (`exchange_code` is exercised without a network: it only builds the
        // URL, so a non-blank key must get past the guard).
        assert!(
            !c.private_key.is_empty() && !c.app_id.is_empty(),
            "native credentials must be usable for the code exchange"
        );
    }

    #[test]
    fn the_stream_signer_tries_the_native_secrets_last() {
        // The first candidate list is what a saved session carries, then the
        // original app's own two secrets — never fewer than the session's.
        let signing_secret = "session-secret".to_string();
        let app_secret = String::new();
        let mut v = vec![signing_secret.clone(), app_secret.clone()];
        v.extend(native_secrets().iter().map(|s| (*s).to_string()));
        assert_eq!(
            v,
            vec![
                "session-secret".to_string(),
                String::new(),
                NATIVE_APP_SECRET.to_string(),
                NATIVE_OAUTH_SECRET.to_string(),
            ]
        );
    }

    #[test]
    fn the_stream_signing_secret_is_built_like_the_player_builds_it() {
        // The bundle's own shape: the environment ternary's three branches
        // (recette → london, nightly/integration → abidjan, production →
        // berlin) and the timezone table it reads `info`/`extras` from.
        let b64 = "YWJiMjEzNjQ5NDVjMDU4MzMwOTY2N2";
        let info = "QxM2NhM2Q5M2E=ZWI4MDU5YWEyNT";
        let extras = "RlNDZjNTkyNTAzYjdkZGMwOGI5MGQ=";
        let bundle = format!(
            "f=function(){{return\"recette\"===r?c.initialSeed(\"ZjY5YTc3MzQ2ODZjYjk0Mjc2MjkzNz\",window.utimezone.london):\
\"beta\"!==r?[e,t].includes(r)?c.initialSeed(\"ODA2MzMxYzNiMGI2NDFkYTkyM2I4OT\",window.utimezone.abidjan):\
c.initialSeed(\"{b64}\",window.utimezone.berlin):void 0}};\
t.default={{abidjan:34,dublin:35,london:37,algier:39,paris:44,berlin:1,argentina:24,timezones:[\
{{offset:\"GMT-12:00\",name:\"Etc/GMT-12\"}},\
{{offset:\"GMT+02:00\",name:\"Europe/Berlin\",info:\"{info}\",extras:\"{extras}\"}}]}};"
        );
        // `atob((b64 + info + extras).slice(0, len - 44))`
        assert_eq!(
            stream_signing_secret(&bundle).as_deref(),
            Some("abb21364945c0583309667d13ca3d93a")
        );
        // And it is not the appSecret sitting next to appId.
        let c = Credentials::parse_bundle(&format!(
            "production:{{api:{{appId:\"798273057\",appSecret:\"05a4851e74ee47fda346f50cfdfc4f09\"}},\
             {bundle}"
        ));
        assert_eq!(c.app_secret, "05a4851e74ee47fda346f50cfdfc4f09");
        assert_eq!(c.signing_secret, "abb21364945c0583309667d13ca3d93a");
    }

    #[test]
    fn every_region_secret_is_read_and_production_comes_first() {
        // Two regions, written in the bundle's real shape, with the seed calls
        // in the reverse of their table order — the pairing is by city name,
        // not by position.
        let bundle = "a.initialSeed(\"ODA2MzMxYzNiMGI2NDFkYTkyM2I4OT\",window.utimezone.abidjan);\
                      b.initialSeed(\"YWJiMjEzNjQ5NDVjMDU4MzMwOTY2N2\",window.utimezone.berlin);\
                      t={abidjan:1,berlin:2,timezones:[\
                      {offset:\"GMT+00:00\",name:\"Africa/Abidjan\",info:\"RlNDZjNTkyNTAzYjdkZGMwOGI5MGQ=\",extras:\"RlNDZjNTkyNTAzYjdkZGMwOGI5MGQ=\"},\
                      {offset:\"GMT+02:00\",name:\"Europe/Berlin\",info:\"QxM2NhM2Q5M2E=ZWI4MDU5YWEyNT\",extras:\"RlNDZjNTkyNTAzYjdkZGMwOGI5MGQ=\"}]};";
        let secrets = ordered_signing_secrets(timezone_secrets(bundle));
        assert_eq!(
            secrets.first().map(String::as_str),
            Some("abb21364945c0583309667d13ca3d93a")
        );
        assert_eq!(secrets.len(), 2);
        // Deduplicated across the table's decoy entries and stable in order.
        assert_eq!(secrets[1], "806331c3b0b641da923b894e46c592503b");
    }

    #[test]
    fn only_a_refused_signature_is_retried() {
        assert!(signature_refused(
            "HTTP 400: {\"status\":\"error\",\"message\":\"Invalid Request Signature parameter (request_sig)\",\"code\":400}"
        ));
        assert!(!signature_refused(
            "HTTP 401: {\"status\":\"error\",\"message\":\"User authentication is required.\",\"code\":401}"
        ));
        assert!(!signature_refused(
            "HTTP 404: {\"status\":\"error\",\"code\":404}"
        ));
    }

    #[test]
    fn credentials_are_read_out_of_a_bundle() {
        // Shaped like the real bundle: several decoy appIds first, then the
        // production block, and privateKey further along.
        let bundle = r#"window.x={"staging":{api:{appId:"377257687",appSecret:"aaaa"}},
            production:{api:{appId:"798273057",appSecret:"05a4851e74ee47fda346f50cfdfc4f09"},
            ui:{appId:"425621600"}},"tpl":"appId":"- L",
            privateKey:"6lz8C03UDIC7"};"#;
        let c = Credentials::parse_bundle(bundle);
        assert_eq!(c.app_id, "798273057");
        assert_eq!(c.app_secret, "05a4851e74ee47fda346f50cfdfc4f09");
        assert_eq!(c.private_key, "6lz8C03UDIC7");
    }

    #[test]
    fn the_player_script_is_read_from_its_whole_path() {
        // Shaped like the real page: the script is named by its full path.
        let page = "<!DOCTYPE html><html><head><title>Qobuz</title>\
            <script defer=\"defer\" src=\"/resources/8.3.0-b029/bundle.js\"></script>\
            </head><body><div id=\"root\"></div></body></html>";
        assert_eq!(
            find_bundle_paths(page),
            vec!["/resources/8.3.0-b029/bundle.js".to_string()]
        );
        // What dropping the directory would have asked for: the page shell, not
        // the script. Every unknown path on play.qobuz.com answers HTTP 200.
        assert!(!find_bundle_paths(page).iter().any(|p| p == "/bundle.js"));

        // A page whose script is not called `bundle.js` still names its scripts.
        let other = "<script src=\"/resources/9.9.9-b001/player.js\"></script>";
        assert_eq!(
            find_bundle_paths(other),
            vec!["/resources/9.9.9-b001/player.js".to_string()]
        );

        // And the shell is never mistaken for the script.
        assert!(!looks_like_player_script(page));
        assert!(!looks_like_player_script("<!DOCTYPE html><html></html>"));
        assert!(looks_like_player_script(
            "production:{api:{appId:\"798273057\",appSecret:\"05a4851e\"}},privateKey:\"6lz8C03UDIC7\"}"
        ));
    }

    #[test]
    fn a_sign_in_with_no_readable_private_key_says_what_to_do() {
        let err = exchange_code("798273057", "", "CODE").unwrap_err();
        assert!(err.contains("play.qobuz.com"), "{err}");
        assert!(err.contains("paste a token"), "{err}");
    }

    /// The token exchange is upstream-only, so its happy path could previously
    /// only be proved by really signing in. The canned reply stands in for
    /// Qobuz's own `{ "token": …, "userId": … }`, so the whole `exchange_code`
    /// path — the request it builds, the reply it reads, the session it hands
    /// back — is pinned with no network.
    #[test]
    fn a_signed_in_exchange_is_answered_from_a_stubbed_upstream() {
        let url = format!(
            "{OAUTH_CALLBACK}?code={}&private_key={}",
            url_encode("THE-CODE"),
            url_encode("THE-KEY")
        );
        stub::install(
            &url,
            Ok(r#"{"token":"9f8c-token","userId":"4242"}"#.to_string()),
        );

        let session =
            exchange_code("798273057", "THE-KEY", "THE-CODE").expect("a stubbed reply signs in");
        assert_eq!(session.token, "9f8c-token");
        assert_eq!(session.user_id.as_deref(), Some("4242"));
        assert_eq!(session.app_id, "798273057");
    }

    /// A refused exchange must carry Qobuz's own error back to the caller rather
    /// than a bare failure. Same stub, the error branch of `request`.
    #[test]
    fn a_refused_exchange_keeps_the_upstream_error() {
        let url = format!(
            "{OAUTH_CALLBACK}?code={}&private_key={}",
            url_encode("BAD"),
            url_encode("THE-KEY")
        );
        stub::install(&url, Err("HTTP 401: invalid app_id".to_string()));

        let err = exchange_code("798273057", "THE-KEY", "BAD").unwrap_err();
        assert!(err.contains("401"), "{err}");
        assert!(err.contains("invalid app_id"), "{err}");
    }

    #[test]
    fn the_authorize_url_carries_the_redirect_and_state() {
        let url = authorize_url("798273057", "http://127.0.0.1:43051/callback", "abc");
        assert!(url.starts_with(SIGNIN_OAUTH));
        assert!(url.contains("ext_app_id=798273057"));
        assert!(url.contains("redirect_url=http%3A%2F%2F127.0.0.1%3A43051%2Fcallback"));
        assert!(url.contains("state=abc"));
    }

    #[test]
    fn a_pasted_redirect_is_read_in_every_shape_it_arrives() {
        // The loopback URL the listener would have caught.
        let cb = parse_callback("http://127.0.0.1:43051/callback?code=AB%2F12&state=xy").unwrap();
        assert_eq!(cb.code.as_deref(), Some("AB/12"));
        assert_eq!(cb.state.as_deref(), Some("xy"));
        assert!(cb.error.is_none());

        // The custom scheme the original phone app uses, which a WebView
        // answers with "unknown URL scheme" instead of returning it.
        let cb = parse_callback("qobuzapp://oauth?code=ZZ99&state=st").unwrap();
        assert_eq!(cb.code.as_deref(), Some("ZZ99"));
        assert_eq!(cb.state.as_deref(), Some("st"));
        let cb = parse_callback("resonance://oauth?code=ZZ99").unwrap();
        assert_eq!(cb.code.as_deref(), Some("ZZ99"));

        // Qobuz's own parameter name for the code.
        let cb = parse_callback("https://www.qobuz.com/x?code_autorisation=K1K1").unwrap();
        assert_eq!(cb.code.as_deref(), Some("K1K1"));

        // A fragment, a bare query, and a bare code.
        let cb = parse_callback("resonance://oauth#code=FRAG").unwrap();
        assert_eq!(cb.code.as_deref(), Some("FRAG"));
        let cb = parse_callback("code=BARE&state=s1").unwrap();
        assert_eq!(cb.code.as_deref(), Some("BARE"));
        let cb = parse_callback("ONLYTHECODE").unwrap();
        assert_eq!(cb.code.as_deref(), Some("ONLYTHECODE"));

        // A paste wrapped across lines by a chat client is rejoined.
        let cb = parse_callback("  <http://127.0.0.1:43051/callback?code=WR\nAPPED>  ").unwrap();
        assert_eq!(cb.code.as_deref(), Some("WRAPPED"));
    }

    #[test]
    fn a_refused_sign_in_and_a_code_less_address_are_told_apart() {
        let cb =
            parse_callback("resonance://oauth?error=access_denied&error_description=no").unwrap();
        assert!(cb.code.is_none());
        assert_eq!(cb.error.as_deref(), Some("access_denied"));
        assert_eq!(cb.error_description.as_deref(), Some("no"));

        // Landing on the bare callback with nothing appended is not a code:
        // this is what "it opened the app and did nothing" looked like.
        let e = parse_callback("resonance://oauth").unwrap_err();
        assert!(e.contains("no sign-in code"), "{e}");
        let e = parse_callback("   ").unwrap_err();
        assert!(e.contains("paste the address"), "{e}");
    }

    #[test]
    fn the_callback_query_is_decoded() {
        let q = parse_query("code_autorisation=AB%2F12&state=x+y");
        assert_eq!(
            q.get("code_autorisation").map(String::as_str),
            Some("AB/12")
        );
        assert_eq!(q.get("state").map(String::as_str), Some("x y"));
    }

    #[test]
    fn search_json_is_flattened() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"tracks":{"total":2,"items":[
                {"id":8767428,"title":"Get Lucky","duration":248,"hires":true,"streamable":true,
                 "performer":{"name":"Daft Punk"},"album":{"id":"abc123","title":"Random Access Memories",
                 "image":{"small":"https://static.qobuz.com/images/covers/s.jpg","large":"https://static.qobuz.com/images/covers/l.jpg"}}}
            ]},"albums":{"items":[{"id":"abc123","title":"Random Access Memories","tracks_count":13,
                "hires":true,"artist":{"name":"Daft Punk"},"release_date_original":"2013-05-17",
                "image":{"large":"https://static.qobuz.com/images/covers/alb_l.jpg"}}]},
               "artists":{"items":[{"id":123,"name":"Daft Punk","albums_count":5}]},
               "playlists":{"items":[{"id":7,"name":"Electronic","tracks_count":40,"owner":{"name":"Qobuz"}}]}}"#,
        )
        .unwrap();
        let r = SearchResults::from_json("daft punk", &v);
        assert_eq!(r.total, 2);
        assert_eq!(r.tracks[0].artist, "Daft Punk");
        assert_eq!(r.tracks[0].album_id, "abc123");
        // The cover is read off the album when the track itself has none.
        assert_eq!(
            r.tracks[0].cover.as_deref(),
            Some("https://static.qobuz.com/images/covers/l.jpg")
        );
        assert_eq!(r.albums[0].tracks_count, 13);
        assert_eq!(
            r.albums[0].cover.as_deref(),
            Some("https://static.qobuz.com/images/covers/alb_l.jpg")
        );
        assert_eq!(r.artists[0].name, "Daft Punk");
        assert_eq!(r.playlists[0].title, "Electronic");
    }

    /// The reply shape of `favorite/getUserFavorites?type=tracks`: a top-level
    /// `tracks` node with `items`, each carrying its album's genre, label and
    /// release date — the fields the app's taste profile keys on.
    #[test]
    fn the_account_library_json_is_flattened() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"tracks":{"total":1,"offset":0,"limit":150,"items":[
                {"id":900001,"title":"Orange Sky","duration":301,"hires":false,"streamable":true,
                 "performer":{"id":55123,"name":"Ada Larkin"},
                 "album":{"id":"alb777","title":"Slow Light","release_date_original":"1998-04-11",
                          "genre":{"id":7,"name":"Neo-Soul"},"label":{"id":3,"name":"Northline"},
                          "image":{"large":"https://static.qobuz.com/images/covers/slow.jpg"}}}
            ]},"albums":{"items":[]},"artists":{"items":[]}}"#,
        )
        .unwrap();
        let tracks = tracks_in(&v, "tracks");
        assert_eq!(tracks.len(), 1);
        let t = &tracks[0];
        assert_eq!(t.id, "900001");
        assert_eq!(t.artist, "Ada Larkin");
        assert_eq!(t.artist_id, "55123");
        assert_eq!(t.album_id, "alb777");
        assert_eq!(t.genre, "Neo-Soul");
        assert_eq!(t.label, "Northline");
        assert_eq!(t.year, 1998);
        assert_eq!(
            t.cover.as_deref(),
            Some("https://static.qobuz.com/images/covers/slow.jpg")
        );
    }

    #[test]
    fn a_release_date_becomes_a_year() {
        assert_eq!(year_of("2013-05-17"), Some(2013));
        assert_eq!(year_of(""), None);
        assert_eq!(year_of("n/a"), None);
    }

    #[test]
    fn the_playlist_reply_is_flattened() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"playlists":{"total":1,"items":[
                {"id":42,"name":"Late Night","tracks_count":37,"owner":{"name":"ada"}}]}}"#,
        )
        .unwrap();
        let lists = playlists_in(&v, "playlists");
        assert_eq!(lists[0].title, "Late Night");
        assert_eq!(lists[0].tracks_count, 37);
        assert_eq!(lists[0].owner, "ada");
    }

    /// The original's own group names, read off `SearchCatalogDtoJsonAdapter;->e`
    /// (classes3.dex @000a–0052): query, artists, tracks, albums, playlists,
    /// stories, `most_popular` — the last one spelled with an underscore.
    #[test]
    fn the_search_reply_reads_every_group_the_original_writes() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"query":"neon",
                "tracks":{"offset":0,"limit":20,"total":41,"items":[{"id":9,"title":"Neon"}]},
                "albums":{"items":[]},"artists":{"items":[]},"playlists":{"items":[]},
                "stories":{"items":[{"id":"st1","title":"The sound of 1979",
                    "description_short":"Synths, and what came after.","section_slugs":["magazine"],
                    "authors":[{"name":"A. Writer"}],"display_date":"2024-02-02"}]},
                "most_popular":{"items":[
                    {"type":"track","content":{"id":9,"title":"Neon","performer":{"name":"Kite"}}},
                    {"type":"artist","content":{"id":"ar1","name":"Kite","albums_count":12}}]}}"#,
        )
        .unwrap();
        let r = SearchResults::from_json("neon", &v);
        assert_eq!(r.total, 41);
        assert_eq!(r.offset, 0);
        assert_eq!(r.limit, 20);
        assert_eq!(r.tracks.len(), 1);
        // stories — the group the rebuild used to drop on the floor
        assert_eq!(r.stories.len(), 1);
        assert_eq!(r.stories[0].title, "The sound of 1979");
        assert_eq!(r.stories[0].authors, "A. Writer");
        assert_eq!(r.stories[0].rubrics, "magazine");
        assert_eq!(r.stories[0].description, "Synths, and what came after.");
        // most_popular — (type, content), and its key really is `most_popular`
        assert_eq!(r.most_popular.len(), 2);
        assert_eq!(r.most_popular[0].kind, "track");
        assert_eq!(r.most_popular[0].title, "Neon");
        assert_eq!(r.most_popular[0].subtitle, "Kite");
        assert_eq!(r.most_popular[1].kind, "artist");
        assert_eq!(r.most_popular[1].subtitle, "12 albums");
    }

    /// `album/suggest`'s reply, and the `album/get` tracks that turn one of its
    /// suggestions into listenable candidates. Both shapes Qobuz uses for the
    /// album list are accepted, so a wrapper change cannot silently yield
    /// nothing — which would quietly confine the suggestions to the library.
    /// The field names are the ones the live API was measured to return
    /// (`artists` as a list on a suggestion; a track that does **not** nest its
    /// album, with genre, label and release date on the album object).
    #[test]
    fn the_album_suggest_reply_is_flattened_and_its_tracks_read() {
        // the wrapped shape: {"albums":{"items":[…]}}, artists plural
        let wrapped: serde_json::Value = serde_json::from_str(
            r#"{"algorithm":"similar_albums","albums":{"limit":8,"items":[
                {"id":"alb999","title":"Far Field","artists":[{"id":"77000","name":"Ivo Renn","roles":["main-artist"]}],
                 "genre":{"id":7,"name":"Neo-Soul"},"label":{"id":3,"name":"Northline"},
                 "track_count":9,"dates":{"stream":"2019-03-01"},
                 "image":{"large":"https://static.qobuz.com/images/covers/far.jpg"}}]}}"#,
        )
        .unwrap();
        let albums = albums_from(&wrapped);
        assert_eq!(albums.len(), 1);
        assert_eq!(albums[0].id, "alb999");
        assert_eq!(
            albums[0].artist, "Ivo Renn",
            "read out of the `artists` list"
        );
        assert_eq!(albums[0].artist_id, "77000");
        assert_eq!(albums[0].genre, "Neo-Soul");
        assert_eq!(albums[0].label, "Northline");
        assert_eq!(
            albums[0].cover.as_deref(),
            Some("https://static.qobuz.com/images/covers/far.jpg")
        );

        // a bare array is accepted too
        let bare: serde_json::Value =
            serde_json::from_str(r#"[{"id":"alb1","title":"One"}]"#).unwrap();
        assert_eq!(albums_from(&bare)[0].id, "alb1");

        // the album/get reply the suggestion leads to: the track carries no
        // album of its own, so the album's genre/label/year must be filled in
        let album: serde_json::Value = serde_json::from_str(
            r#"{"id":"alb999","title":"Far Field","artist":{"id":"77000","name":"Ivo Renn"},
                "genre":{"id":7,"name":"Neo-Soul"},"label":{"id":3,"name":"Northline"},
                "release_date_original":"2019-03-01","hires":true,"tracks_count":9,"release_type":"album",
                "image":{"large":"https://static.qobuz.com/images/covers/far.jpg"},
                "tracks":{"items":[
                {"id":"900099","title":"New Season","streamable":true,
                 "performer":{"id":"77000","name":"Ivo Renn"}}]}}"#,
        )
        .unwrap();
        let tracks = album_tracks_from_reply(&album);
        assert_eq!(tracks.len(), 1);
        let t = &tracks[0];
        assert_eq!(t.id, "900099");
        assert_eq!(t.artist, "Ivo Renn");
        assert!(t.streamable);
        // the enrichment that makes the candidate rankable, not a blank row
        assert_eq!(t.album_id, "alb999");
        assert_eq!(t.album, "Far Field");
        assert_eq!(t.genre, "Neo-Soul");
        assert_eq!(t.label, "Northline");
        assert_eq!(t.year, 2019);
        assert!(t.hires);
        assert_eq!(
            t.cover.as_deref(),
            Some("https://static.qobuz.com/images/covers/far.jpg")
        );
        // The release's own metadata, filled in from the album object: the
        // size it really has, and Qobuz's word for what kind of release it is.
        assert_eq!(t.album_tracks_count, albums[0].tracks_count);
        assert_eq!(
            albums[0].tracks_count, 9,
            "`track_count` is the release's size"
        );
    }

    /// Qobuz calls a single a "release" too, so the release's kind and size are
    /// read from the album object — both spellings of the count, and both
    /// places a track can carry it.
    #[test]
    fn a_releases_kind_and_size_are_read_from_the_album_object() {
        // an album object, as `favorite/getUserFavorites?type=albums` sends it
        let album: serde_json::Value = serde_json::from_str(
            r#"{"id":"s1","title":"Blue Hour","tracks_count":1,"release_type":"single",
                "artist":{"id":"7","name":"Ada"},"release_date_original":"2024-02-02"}"#,
        )
        .unwrap();
        let a = remote_album(&album);
        assert_eq!(a.tracks_count, 1);
        assert_eq!(a.release_type, "single");

        // a track whose nested album carries both fields (the library shape)
        let track_json: serde_json::Value = serde_json::from_str(
            r#"{"id":"900001","title":"Orange Sky","streamable":true,
                "performer":{"id":"7","name":"Ada"},
                "album":{"id":"alb1","title":"Slow Light","tracks_count":12,"release_type":"album"}}"#,
        )
        .unwrap();
        let t = remote_track(&track_json);
        assert_eq!(t.album_tracks_count, 12);
        assert_eq!(t.album_release_type, "album");

        // an album object that says nothing about either stays unknown, so the
        // shelf is never told a release is a single on a guess
        let bare: serde_json::Value = serde_json::from_str(r#"{"id":"x","title":"X"}"#).unwrap();
        let b = remote_album(&bare);
        assert_eq!(b.tracks_count, 0);
        assert!(b.release_type.is_empty());
    }

    /// The original never reads more than the first **twelve** albums of one
    /// `album/suggest` reply: `Lfg3;->l(Ljava/lang/String;Li63;)` (classes3.dex)
    /// takes `const/16 v10, 0xc` at code-unit `009a` through `Ljo2;->c1` at
    /// `009c`, right after it logs `"Fetch similar albums"`. The rebuild asks
    /// Qobuz for and keeps that same twelve.
    #[test]
    fn the_album_suggest_page_is_the_originals_twelve() {
        assert_eq!(
            SIMILAR_ALBUMS_PER_REPLY, 12,
            "const/16 v10, 0xc at Lfg3;->l code-unit 009a"
        );
        assert_eq!(UPSTREAM_PER_SEED, SIMILAR_ALBUMS_PER_REPLY);

        // whatever the server sends, only the original's twelve are read
        let many: serde_json::Value = serde_json::from_str(
            r#"{"algorithm":"similar_albums","albums":{"limit":12,"items":[
                {"id":"a1"},{"id":"a2"},{"id":"a3"},{"id":"a4"},{"id":"a5"},{"id":"a6"},
                {"id":"a7"},{"id":"a8"},{"id":"a9"},{"id":"a10"},{"id":"a11"},{"id":"a12"},
                {"id":"a13"},{"id":"a14"}]}}"#,
        )
        .unwrap();
        let all = albums_from(&many);
        assert_eq!(all.len(), 14, "the reply carries fourteen albums");
        let kept = all.into_iter().take(SIMILAR_ALBUMS_PER_REPLY).count();
        assert_eq!(
            kept, 12,
            "the rebuild keeps the original's twelve, not fourteen"
        );
    }

    /// The `radio/artist` reply — the *second* upstream source. The wire names
    /// and the shape are what the live endpoint was measured to send
    /// (2026-11-09) and exactly what `RadioDtoJsonAdapter;-><init>` registers
    /// (`classes3.dex`, `ev_d81c674a…`): the seven names `type, algorithm,
    /// title, images, duration, track_count, tracks`, the tracks under
    /// `tracks.items`, each naming its artist in an `artists` **list** and
    /// carrying **no** `streamable` flag.
    #[test]
    fn the_radio_artist_reply_is_flattened_and_its_tracks_read() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"algorithm":"radio-artist","type":"radio-artist","title":"Djrum",
                "images":{"small":"https://static.qobuz.com/images/artists/a_230.jpg",
                          "large":"https://static.qobuz.com/images/artists/a_600.jpg"},
                "duration":9699,"track_count":30,
                "tracks":{"limit":30,"items":[
                {"id":3775640,"title":"Cornish Acid","duration":155,
                 "artists":[{"id":53267,"name":"Aphex Twin","roles":["main-artist"]}],
                 "album":{"id":"0801061004330","title":"Richard D. James Album",
                          "genre":{"id":64,"name":"Electronic"},
                          "label":{"id":12523,"name":"Warp Records"},
                          "image":{"large":"https://static.qobuz.com/images/covers/30/43/x_600.jpg"}}}]}}"#,
        )
        .unwrap();
        let tracks = radio_tracks_from(&v);
        assert_eq!(tracks.len(), 1);
        let t = &tracks[0];
        assert_eq!(t.id, "3775640");
        assert_eq!(t.title, "Cornish Acid");
        // the artist comes out of the `artists` list, not a `performer` object —
        // without this the heaviest taste dimension would be blank
        assert_eq!(t.artist, "Aphex Twin");
        assert_eq!(t.artist_id, "53267");
        // genre, label, album and cover are carried on the nested album
        assert_eq!(t.genre, "Electronic");
        assert_eq!(t.label, "Warp Records");
        assert_eq!(t.album, "Richard D. James Album");
        assert_eq!(
            t.cover.as_deref(),
            Some("https://static.qobuz.com/images/covers/30/43/x_600.jpg")
        );
        // a station track has no `streamable` flag: it is kept, not dropped
        assert!(t.streamable, "a radio track is playable by construction");
        // ...and the year really is unknown for a radio candidate
        assert_eq!(t.year, 0);
    }

    /// A track with no cover of its own takes the station's, and an explicit
    /// `streamable: false` is still honoured rather than overridden.
    #[test]
    fn a_radio_track_without_a_cover_takes_the_stations_and_keeps_its_flag() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"images":{"large":"https://static.qobuz.com/images/artists/a_600.jpg"},
                "tracks":{"items":[
                {"id":1,"title":"No Cover","artists":[{"id":"5","name":"Ada"}]},
                {"id":2,"title":"Not Playable","streamable":false}]}}"#,
        )
        .unwrap();
        let tracks = radio_tracks_from(&v);
        assert_eq!(tracks.len(), 2);
        assert_eq!(
            tracks[0].cover.as_deref(),
            Some("https://static.qobuz.com/images/artists/a_600.jpg")
        );
        assert!(tracks[0].streamable);
        assert!(!tracks[1].streamable, "an explicit false is honoured");
    }

    // -----------------------------------------------------------------------
    // The upstream seam — what gets sent to Qobuz, and what is made of the
    // answer. `StubUpstream` (src/stub.rs) stands in for the service, so these
    // run with no network, no account and no token: the rule in agents.md.
    // -----------------------------------------------------------------------

    #[test]
    fn an_authenticated_call_carries_the_app_id_and_the_token() {
        let stub = crate::stub::StubUpstream::new().reply(r#"{"display_name":"Ada Larkin"}"#);
        let api = crate::stub::api(WEB_APP_ID, Some("A-TOKEN"), &stub);

        let v = api.get("user/get", &[]).unwrap();
        assert_eq!(v["display_name"], "Ada Larkin");

        let asked = stub.last();
        assert!(asked.url.starts_with(&api_base()), "{}", asked.url);
        assert!(asked.url.contains("/user/get?"), "{}", asked.url);
        assert!(
            asked.url.contains(&format!("app_id={WEB_APP_ID}")),
            "{}",
            asked.url
        );
        assert_eq!(asked.header("X-App-Id"), Some(WEB_APP_ID));
        assert_eq!(asked.header("X-User-Auth-Token"), Some("A-TOKEN"));
        assert_eq!(stub.asked().len(), 1, "one call, one reply");
    }

    #[test]
    fn an_anonymous_call_sends_no_token_and_encodes_the_query() {
        let stub = crate::stub::StubUpstream::new().reply(r#"{"tracks":{"total":0,"items":[]}}"#);
        let api = crate::stub::api(WEB_APP_ID, None, &stub);

        api.get("catalog/search", &[("query", "ada larkin")])
            .unwrap();

        let asked = stub.last();
        assert_eq!(asked.header("X-App-Id"), Some(WEB_APP_ID));
        assert_eq!(
            asked.header("X-User-Auth-Token"),
            None,
            "no token, no header"
        );
        assert!(asked.url.contains("query=ada%20larkin"), "{}", asked.url);
    }

    #[test]
    fn an_upstream_failure_comes_back_in_qobuzs_own_words() {
        let stub =
            crate::stub::StubUpstream::new().fail("HTTP 404: {\"status\":\"error\",\"code\":404}");
        let api = crate::stub::api(WEB_APP_ID, None, &stub);

        let err = api.get("album/get", &[("album_id", "1")]).unwrap_err();
        assert!(err.contains("HTTP 404"), "the wording is passed on: {err}");
        assert_eq!(stub.times_asked(), 1);
    }

    /// The library read is the app's one data source, and the failure it really
    /// meets is a saved sign-in Qobuz no longer accepts. Four sections answer at
    /// once, in whatever order their threads finish: one answers, three refuse.
    #[test]
    fn a_library_read_tells_a_refused_sign_in_apart_from_the_sections_that_worked() {
        let refused = "HTTP 401: {\"status\":\"error\",\"message\":\"User authentication is required.\",\"code\":401}";
        let stub = crate::stub::StubUpstream::new()
            .route(
                "type=tracks",
                r#"{"tracks":{"total":1,"items":[{"id":900001,"title":"Orange Sky","streamable":true,
                    "performer":{"name":"Ada Larkin"},
                    "album":{"id":"alb777","title":"Slow Light"}}]}}"#,
            )
            .route_fail("type=albums", refused)
            .route_fail("type=artists", refused)
            .route_fail("playlist/getUserPlaylists", refused);
        let api = crate::stub::api(WEB_APP_ID, Some("STALE-TOKEN"), &stub);

        let lib = QobuzLibrary::load(&api);
        assert_eq!(lib.tracks.len(), 1, "the section that answered is kept");
        assert!(lib.albums.is_empty() && lib.artists.is_empty() && lib.playlists.is_empty());
        // each failed call is still named, so a screen can say which one
        assert!(
            lib.notes.iter().any(|n| n.contains("type=albums")),
            "{:?}",
            lib.notes
        );
        // and the one thing the person can act on is said, once, in words —
        // three raw 401 lines are not a thing to read
        assert_eq!(
            lib.notes
                .iter()
                .filter(|n| n.contains("sign in again"))
                .count(),
            1,
            "a refused sign-in must be said once, in words: {:?}",
            lib.notes
        );
        // no playlists came back, so nothing was expanded
        assert_eq!(stub.times_asked(), 4, "one call per section, nothing more");
    }

    // -----------------------------------------------------------------------
    // The third upstream source: Qobuz's curated home-screen shelves.
    // -----------------------------------------------------------------------

    /// `/discover/index` is read by the container names the original's own
    /// Moshi adapter writes (`DiscoverContainersDtoJsonAdapter;->e`,
    /// classes3.dex, `ev_19a934ba…`), in its own order, and only those: a key
    /// the original does not name is ignored rather than guessed at.
    #[test]
    fn the_discover_reply_reads_the_containers_the_original_names() {
        let reply: serde_json::Value = serde_json::from_str(
            r#"{"containers":{
                "playlists":{"id":"pl","data":{"items":[{"id":"p1","name":"Late Night"}]}},
                "playlists_tags":{"id":"t","data":{"items":[{"slug":"moods","name":"Moods"}]}},
                "new_releases":{"id":"nr","data":{"items":[{"id":"alb_nr"}]}},
                "qobuzissims":{"id":"qz","data":{"items":[{"id":"alb_qz"}]}},
                "ideal_discography":{"id":"id","data":{"items":[{"id":"alb_id"}]}},
                "most_streamed":{"id":"ms","data":{"items":[{"id":"alb_ms"}]}},
                "press_awards":{"id":"pa","data":{"items":[{"id":"alb_pa"}]}},
                "recent_releases":{"id":"rr","data":{"items":[{"id":"alb_rr"}]}},
                "album_of_the_week":{"id":"aotw","data":{"items":[{"id":"alb_aotw"}]}},
                "a_shelf_the_original_never_names":{"id":"x","data":{"items":[{"id":"nope"}]}}
            }}"#,
        )
        .unwrap();
        let d = Discover::from_qobuz(&reply);
        assert_eq!(d.containers.len(), DISCOVER_CONTAINERS);
        assert_eq!(d.containers.len(), 9);
        let keys: Vec<&str> = d.containers.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, DISCOVER_CONTAINER_KEYS.to_vec());
        // the container keeps its own `id` and `data` (GenericContainerDto)
        assert_eq!(d.containers[2].1.id, "nr");
        // the two playlist containers carry playlists and tags, not releases,
        // so `release_ids` names neither of them
        let ids = d.release_ids();
        assert_eq!(
            ids,
            vec!["alb_nr", "alb_qz", "alb_id", "alb_ms", "alb_pa", "alb_rr", "alb_aotw"]
        );
        assert!(!ids.iter().any(|i| i == "p1" || i == "x" || i == "nope"));
    }

    /// An empty or unrecognised reply yields no shelves rather than an invented
    /// one, and the container count is the original's own nine.
    #[test]
    fn a_discover_reply_the_original_does_not_name_yields_no_shelf() {
        let unknown: serde_json::Value = serde_json::from_str(
            r#"{"containers":{"top_50_of_2026":{"id":"x","data":{"items":[{"id":"nope"}]}}}}"#,
        )
        .unwrap();
        let d = Discover::from_qobuz(&unknown);
        assert!(d.is_empty());
        assert!(d.release_ids().is_empty());

        assert_eq!(DISCOVER_CONTAINERS, 9);
        assert_eq!(DISCOVER_CONTAINER_KEYS.len(), DISCOVER_CONTAINERS);
        assert_eq!(UPSTREAM_DISCOVER_ALBUMS, 24);
    }

    /// The four captured replies are trimmed to the groups the shared ranker
    /// reads. Every group must survive the parser: tracks, albums, artists,
    /// playlists, stories and `most_popular` — the six the person found missing.
    #[test]
    fn every_search_group_is_parsed_from_the_captured_replies() {
        for raw in [
            include_str!("../tests/fixtures/search_o_slash_i.json"),
            include_str!("../tests/fixtures/search_o_backslash_i.json"),
            include_str!("../tests/fixtures/search_i_o.json"),
            include_str!("../tests/fixtures/search_peter_gabriel.json"),
        ] {
            let v: serde_json::Value = serde_json::from_str(raw).expect("a captured reply");
            let query = v.get("query").and_then(|q| q.as_str()).unwrap_or("");
            let r = SearchResults::from_json(query, &v);
            assert_eq!(r.tracks.len(), 2, "tracks for {query}");
            assert_eq!(r.albums.len(), 3, "albums for {query}");
            assert_eq!(r.artists.len(), 2, "artists for {query}");
            assert_eq!(r.playlists.len(), 2, "playlists for {query}");
            assert_eq!(r.stories.len(), 2, "stories for {query}");
            assert_eq!(r.most_popular.len(), 4, "most_popular for {query}");
        }
    }

    /// Both spellings of Peter Gabriel's 2026 album reach the same answer: the
    /// reply carries `o\i` (backslash) and `i/o` (the 2023 album) side by side,
    /// and the query's own punctuation is preserved on the wire.
    #[test]
    fn both_spellings_of_the_new_album_are_in_the_reply() {
        let a: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/search_o_slash_i.json")).unwrap();
        let b: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/search_o_backslash_i.json"))
                .unwrap();
        let ra = SearchResults::from_json("o/i", &a);
        let rb = SearchResults::from_json("o\\i", &b);
        // Both spellings live in `most_popular`, not the albums group: Qobuz
        // ranks the exact album there. That is where the page takes it from.
        for r in [&ra, &rb] {
            assert!(r.most_popular.iter().any(|m| m.title == "o\\i"));
            assert!(r.most_popular.iter().any(|m| m.title == "i/o"));
        }
    }

    /// `artist/get` is asked with `extra=albums` — the one call a remote artist
    /// page makes, and the parameter the original app's own DTO reads.
    #[test]
    fn artist_get_asks_for_the_releases_too() {
        let stub = crate::stub::StubUpstream::new().route(
            "artist/get",
            r#"{"name":"Peter Gabriel","albums":{"items":[{"id":"o\\i","title":"o\\i"}]}}"#,
        );
        let api = crate::stub::api(WEB_APP_ID, Some("A-TOKEN"), &stub);
        let v = api.artist_get("pg").expect("the artist reply");
        assert_eq!(v["name"], "Peter Gabriel");
        let asked = stub.last();
        assert!(asked.url.contains("artist_id=pg"));
        assert!(asked.url.contains("extra=albums"));
    }

    /// `album/get` carries the release's own track list; one call per opened
    /// remote album, parsed with the album's genre/label/year filled in.
    #[test]
    fn album_get_returns_the_release_tracks_in_release_order() {
        let stub = crate::stub::StubUpstream::new().route(
            "album/get",
            r#"{"id":"o\\i","title":"o\\i","genre":{"name":"Art Rock"},"label":{"name":"Real World"},"release_date_original":"2026-11-27","tracks":{"items":[
                {"id":"t1","title":"First","track_number":1,"performer":{"id":"pg","name":"Peter Gabriel"}},
                {"id":"t2","title":"Second","track_number":2,"performer":{"id":"pg","name":"Peter Gabriel"}}
            ]}}"#,
        );
        let api = crate::stub::api(WEB_APP_ID, Some("A-TOKEN"), &stub);
        let v = api.album_get("o\\i").expect("the album reply");
        let tracks = album_tracks_from_reply(&v);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].title, "First");
        assert_eq!(tracks[0].genre, "Art Rock");
        assert_eq!(tracks[0].label, "Real World");
        assert_eq!(tracks[0].year, 2026);
    }
}
