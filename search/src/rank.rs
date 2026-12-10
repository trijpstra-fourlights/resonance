//! The one results page.
//!
//! A live Qobuz reply and the account's own library used to be two separate
//! lists: a debug panel above and local hits below. This module merges them into
//! the page the person asked for — a top result and the four kinds — scored by
//! one set of rules so the order is explainable:
//!
//! * **quality** on the primary name (track title, album title, artist name,
//!   playlist name), after the same [`normalise`](crate::normalise) the index
//!   uses: exact, exact after a trailing parenthetical, starts-with, contains,
//!   every token, or matched through a secondary field;
//! * **kind prior** (artist > album > track > playlist), so a name that is both
//!   an artist and an album goes to the artist;
//! * **Qobuz's own order** from `most_popular` and from each group, so two
//!   equally good matches keep the order the service chose;
//! * **library prior**, so a record the person already holds wins over the same
//!   record as a remote suggestion, and is badged "in library".
//!
//! All numbers are this rebuild's own (marked `estimated` in `mechanics.json`);
//! the original's ranking is server-side and cannot be read out of the APK.

use serde::{Deserialize, Serialize};

use crate::index::{normalise, tokens_of, Kind};

impl Default for Kind {
    fn default() -> Self {
        Kind::Track
    }
}

/// One item a result page can show, whether it came from the account's library
/// or from a live `catalog/search` reply. The apps convert their own wire types
/// into this record; nothing here knows about Qobuz's JSON.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub kind: Kind,
    /// The real Qobuz id. Empty only when a reply left it out.
    pub id: String,
    /// The primary name the match quality is measured on.
    pub title: String,
    /// Performer, owner, or "N albums" — the line under the title.
    pub artist: String,
    /// The release this track belongs to (empty for an album, artist or
    /// playlist).
    pub album: String,
    /// The real Qobuz album id, so a track row can open its release.
    pub album_id: String,
    /// The real Qobuz artist id, so an album or track row can open its artist.
    pub artist_id: String,
    pub label: String,
    pub genre: String,
    pub year: u16,
    pub duration_s: u32,
    pub hires: bool,
    pub cover: Option<String>,
    /// True when this record is already on the account.
    pub in_library: bool,
    /// The catalogue index when the record is in the library; the app opens that
    /// row directly instead of fetching the release again.
    pub library_id: Option<usize>,
    /// Catalogue-wide plays, used for the small library tie-break.
    pub plays: u32,
    /// Where Qobuz placed this item inside its own group, oldest first.
    pub group_pos: Option<usize>,
    /// Where Qobuz placed this item in `most_popular`, if it did.
    pub top_pos: Option<usize>,
}

/// One Magazine article. The page shows stories last, and they are not
/// clickable in this rebuild: no story reader is built.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Story {
    pub id: String,
    pub title: String,
    pub description: String,
    pub authors: String,
    pub rubrics: String,
    pub image: Option<String>,
    pub display_date: String,
}

/// Every group a live `catalog/search` reply carries, already converted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemoteGroups {
    pub tracks: Vec<Candidate>,
    pub albums: Vec<Candidate>,
    pub artists: Vec<Candidate>,
    pub playlists: Vec<Candidate>,
    pub stories: Vec<Story>,
    /// The reply's `most_popular` group ("Top Results").
    pub top: Vec<Candidate>,
}

impl RemoteGroups {
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
            && self.albums.is_empty()
            && self.artists.is_empty()
            && self.playlists.is_empty()
            && self.stories.is_empty()
            && self.top.is_empty()
    }
}

/// One scored row.
#[derive(Clone, Debug, PartialEq)]
pub struct Ranked {
    pub candidate: Candidate,
    /// 0..1, from the primary-name rules.
    pub quality: f32,
    /// The final number the page is ordered by.
    pub score: f32,
}

impl Ranked {
    pub fn in_library(&self) -> bool {
        self.candidate.in_library
    }
    pub fn kind(&self) -> Kind {
        self.candidate.kind
    }
    pub fn title(&self) -> &str {
        &self.candidate.title
    }
}

/// The finished page. Each section is ordered best first; the screen takes the
/// caps it shows (5 tracks, 8 albums, 6 artists, 6 playlists) and the "Show all"
/// view takes the whole list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub top: Option<Ranked>,
    pub tracks: Vec<Ranked>,
    pub albums: Vec<Ranked>,
    pub artists: Vec<Ranked>,
    pub playlists: Vec<Ranked>,
    pub stories: Vec<Story>,
}

impl Page {
    pub fn is_empty(&self) -> bool {
        self.top.is_none()
            && self.tracks.is_empty()
            && self.albums.is_empty()
            && self.artists.is_empty()
            && self.playlists.is_empty()
            && self.stories.is_empty()
    }

    pub fn all(&self) -> Vec<&Ranked> {
        let mut out: Vec<&Ranked> = Vec::new();
        out.extend(self.tracks.iter());
        out.extend(self.albums.iter());
        out.extend(self.artists.iter());
        out.extend(self.playlists.iter());
        out
    }
}

/// Merge the library's matching rows and every group of a live reply into the
/// one page. A library copy wins: a remote candidate with the same Qobuz id is
/// dropped, and the library row carries the "in library" flag.
pub fn rank(query: &str, library: &[Candidate], remote: &RemoteGroups) -> Page {
    let q = normalise(query);
    if q.is_empty() {
        return Page::default();
    }

    // The library copy wins, by Qobuz id when there is one and by kind + name
    // when a reply left the id out.
    let mut library_keys: std::collections::HashSet<String> = std::collections::HashSet::new();
    for c in library {
        library_keys.insert(candidate_key(c));
    }

    // Merge every group first, then fold the `most_popular` group into the same
    // rows so its order prior is not lost to de-duplication.
    let mut merged: Vec<Candidate> = Vec::new();
    let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

    for c in library {
        let key = candidate_key(c);
        if at.contains_key(&key) {
            continue;
        }
        at.insert(key, merged.len());
        merged.push(c.clone());
    }

    let mut add_remote = |c: Candidate, top_pos: Option<usize>| {
        let key = candidate_key(&c);
        if library_keys.contains(&key) {
            return;
        }
        if let Some(&i) = at.get(&key) {
            let row = &mut merged[i];
            if top_pos.is_some() {
                row.top_pos = top_pos;
            }
            if row.cover.is_none() {
                row.cover = c.cover;
            }
            if row.artist.is_empty() {
                row.artist = c.artist;
            }
            if row.album.is_empty() {
                row.album = c.album;
            }
            if row.library_id.is_none() {
                row.library_id = c.library_id;
            }
            row.in_library |= c.in_library;
            return;
        }
        let mut c = c;
        if top_pos.is_some() {
            c.top_pos = top_pos;
        }
        if c.library_id.is_some() {
            c.in_library = true;
        }
        at.insert(key, merged.len());
        merged.push(c);
    };

    for c in &remote.tracks {
        add_remote(c.clone(), c.top_pos);
    }
    for c in &remote.albums {
        add_remote(c.clone(), c.top_pos);
    }
    for c in &remote.artists {
        add_remote(c.clone(), c.top_pos);
    }
    for c in &remote.playlists {
        add_remote(c.clone(), c.top_pos);
    }
    for (pos, c) in remote.top.iter().enumerate() {
        add_remote(c.clone(), Some(pos));
    }

    let mut tracks: Vec<Ranked> = Vec::new();
    let mut albums: Vec<Ranked> = Vec::new();
    let mut artists: Vec<Ranked> = Vec::new();
    let mut playlists: Vec<Ranked> = Vec::new();

    for candidate in merged {
        let quality = quality_of(&q, &candidate);
        if quality <= 0.0 {
            continue;
        }
        let score = score_of(quality, &candidate);
        let ranked = Ranked {
            candidate,
            quality,
            score,
        };
        match ranked.candidate.kind {
            Kind::Track => tracks.push(ranked),
            Kind::Album => albums.push(ranked),
            Kind::Artist => artists.push(ranked),
            Kind::Playlist => playlists.push(ranked),
        }
    }

    for list in [&mut tracks, &mut albums, &mut artists, &mut playlists] {
        sort_ranked(list);
    }
    let top = [&tracks, &albums, &artists, &playlists]
        .iter()
        .filter_map(|list| list.first().cloned())
        .filter(|r| r.quality >= 0.25)
        .max_by(|a, b| {
            a.score
                .partial_cmp(&b.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

    Page {
        top,
        tracks,
        albums,
        artists,
        playlists,
        stories: remote.stories.clone(),
    }
}

fn sort_ranked(list: &mut [Ranked]) {
    list.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                b.quality
                    .partial_cmp(&a.quality)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| qobuz_order(a).cmp(&qobuz_order(b)))
            .then_with(|| a.candidate.title.cmp(&b.candidate.title))
    });
}

/// Qobuz's own order: `most_popular` first, then the item's place in its group.
fn qobuz_order(r: &Ranked) -> usize {
    r.candidate
        .top_pos
        .unwrap_or(usize::MAX / 2)
        .min(r.candidate.group_pos.unwrap_or(usize::MAX))
}

fn candidate_key(c: &Candidate) -> String {
    if !c.id.trim().is_empty() {
        format!("{:?}:{}", c.kind, c.id.trim())
    } else {
        format!("{:?}:{}", c.kind, normalise(&c.title))
    }
}

/// The score the page is ordered by, from MECHANICS §2.
fn score_of(quality: f32, c: &Candidate) -> f32 {
    let kind_prior = match c.kind {
        Kind::Artist => 4.0,
        Kind::Album => 3.0,
        Kind::Track => 2.0,
        Kind::Playlist => 1.0,
    };
    let top_prior = c.top_pos.map(|p| 8.0 / (1.0 + p as f32)).unwrap_or(0.0);
    let group_prior = c.group_pos.map(|p| 4.0 / (1.0 + p as f32)).unwrap_or(0.0);
    let library_prior = if c.in_library {
        2.0 + (c.plays.min(100) as f32 / 100.0)
    } else {
        0.0
    };
    100.0 * quality + kind_prior + top_prior + group_prior + library_prior
}

/// How well one candidate's primary name matches the query. 0.0 means it only
/// matched somewhere the page does not rank.
pub fn quality_of(q: &str, c: &Candidate) -> f32 {
    let q_tokens = tokens_of(q);
    if q_tokens.is_empty() {
        return 0.0;
    }
    let (primary, stripped) = names(&c.title);
    let mut best: f32 = 0.0;

    if primary == q {
        best = best.max(1.0);
    }
    if stripped == q {
        best = best.max(0.95);
    }
    if starts_with_phrase(&primary, q) {
        best = best.max(0.8);
    }
    if contains_phrase(&primary, q) {
        best = best.max(0.65);
    }
    if all_tokens_match(&primary, &q_tokens) {
        best = best.max(0.5);
    }
    if best > 0.0 {
        return best;
    }

    // Only through a secondary field: artist, album, label, genre — each at
    // 0.3 of its field weight, the same weights the index uses.
    for (text, weight) in secondary_fields(c) {
        let (name, stripped) = names(text);
        if name.is_empty() && stripped.is_empty() {
            continue;
        }
        if name == q || stripped == q || starts_with_phrase(&name, q) || contains_phrase(&name, q) {
            best = best.max(0.3 * weight);
        } else if all_tokens_match(&name, &q_tokens) {
            best = best.max(0.3 * weight);
        }
    }
    // The local index already decided a library row is worth showing; it may
    // have matched one word of a two-word query, or the parent genre the shared
    // record does not carry. Keep those rows low on the page rather than
    // dropping them, so moving to the one page does not make the library's own
    // search narrower than it was. Remote rows get no such floor: they are only
    // shown when the whole query names them.
    if best == 0.0
        && c.in_library
        && q_tokens.iter().any(|t| t.chars().count() >= 2)
    {
        let last = q_tokens.len().saturating_sub(1);
        let matched = q_tokens
            .iter()
            .enumerate()
            .filter(|(i, q)| {
                let prefix_ok = *i == last && (q.chars().count() >= 2 || q_tokens.len() == 1);
                let budget = typo_budget(q);
                token_in_name(&primary, q, prefix_ok, budget)
                    || secondary_fields(c).iter().any(|(text, _)| {
                        let (name, _) = names(text);
                        token_in_name(&name, q, prefix_ok, budget)
                    })
            })
            .count();
        if matched > 0 {
            best = 0.20 * matched as f32 / q_tokens.len() as f32;
        }
    }
    best
}

fn token_in_name(name: &str, q: &str, prefix_ok: bool, budget: usize) -> bool {
    name.split(' ')
        .filter(|w| !w.is_empty())
        .any(|word| word == q || (prefix_ok && word.starts_with(q)) || edit_distance(q, word, budget) <= budget)
}

fn secondary_fields(c: &Candidate) -> Vec<(&str, f32)> {
    match c.kind {
        Kind::Track => vec![
            (c.artist.as_str(), 0.90),
            (c.album.as_str(), 0.70),
            (c.label.as_str(), 0.50),
            (c.genre.as_str(), 0.40),
        ],
        Kind::Album => vec![
            (c.artist.as_str(), 0.90),
            (c.label.as_str(), 0.50),
            (c.genre.as_str(), 0.40),
        ],
        Kind::Artist => vec![(c.genre.as_str(), 0.40)],
        Kind::Playlist => vec![(c.artist.as_str(), 0.50), (c.genre.as_str(), 0.40)],
    }
}

/// The full normalised name and the same name after a trailing parenthetical or
/// a " - … Remaster|Mix|Edition" tail is removed.
fn names(raw: &str) -> (String, String) {
    let stripped = strip_adornment(raw);
    (normalise(raw), normalise(&stripped))
}

fn strip_adornment(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    loop {
        let t = s.trim_end().to_string();
        if t.ends_with(')') {
            if let Some(open) = t.rfind('(') {
                let tail = &t[open + 1..t.len() - 1];
                if !tail.trim().is_empty() && open > 0 {
                    s = t[..open].trim_end().to_string();
                    continue;
                }
            }
        }
        if t.ends_with(']') {
            if let Some(open) = t.rfind('[') {
                let tail = &t[open + 1..t.len() - 1];
                if !tail.trim().is_empty() && open > 0 {
                    s = t[..open].trim_end().to_string();
                    continue;
                }
            }
        }
        if let Some(pos) = t.rfind(" - ") {
            let tail = t[pos + 3..].to_lowercase();
            if [
                " mix", "remix", "edition", "remaster", "version", "deluxe", "bonus", "live",
            ]
            .iter()
            .any(|w| tail.contains(w))
            {
                s = t[..pos].trim_end().to_string();
                continue;
            }
        }
        break;
    }
    s
}

fn starts_with_phrase(name: &str, q: &str) -> bool {
    if name == q {
        return true;
    }
    match name.strip_prefix(q) {
        Some(rest) => rest.starts_with(' '),
        None => false,
    }
}

fn contains_phrase(name: &str, q: &str) -> bool {
    if q.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(pos) = name[from..].find(q) {
        let at = from + pos;
        let before_ok = at == 0 || name.as_bytes()[at - 1] == b' ';
        let end = at + q.len();
        let after_ok = end == name.len() || name.as_bytes()[end] == b' ';
        if before_ok && after_ok {
            return true;
        }
        from = at + 1;
        if from >= name.len() {
            break;
        }
    }
    false
}

fn all_tokens_match(name: &str, q_tokens: &[String]) -> bool {
    let words: Vec<&str> = name.split(' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return false;
    }
    let last = q_tokens.len().saturating_sub(1);
    q_tokens.iter().enumerate().all(|(i, q)| {
        let is_last = i == last;
        // Only the last token is prefix-matched, and only when it is long
        // enough to mean something (or is the whole query).
        let prefix_ok = is_last && (q.chars().count() >= 2 || q_tokens.len() == 1);
        let budget = typo_budget(q);
        words.iter().any(|word| {
            if *word == q {
                true
            } else if prefix_ok && word.starts_with(q.as_str()) {
                true
            } else {
                edit_distance(q, word, budget) <= budget
            }
        })
    })
}

fn typo_budget(q: &str) -> usize {
    let n = q.chars().count();
    if n >= 5 {
        2
    } else if n >= 4 {
        1
    } else {
        0
    }
}

fn edit_distance(a: &str, b: &str, budget: usize) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > budget {
        return budget + 1;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        let mut row_min = cur[0];
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            row_min = row_min.min(cur[j]);
        }
        if row_min > budget {
            return budget + 1;
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn album(
        id: &str,
        title: &str,
        artist: &str,
        group_pos: usize,
        top_pos: Option<usize>,
    ) -> Candidate {
        Candidate {
            kind: Kind::Album,
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            group_pos: Some(group_pos),
            top_pos,
            ..Default::default()
        }
    }

    fn artist(id: &str, name: &str, group_pos: usize, top_pos: Option<usize>) -> Candidate {
        Candidate {
            kind: Kind::Artist,
            id: id.into(),
            title: name.into(),
            group_pos: Some(group_pos),
            top_pos,
            ..Default::default()
        }
    }

    fn track(id: &str, title: &str, artist: &str, group_pos: usize) -> Candidate {
        Candidate {
            kind: Kind::Track,
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            group_pos: Some(group_pos),
            ..Default::default()
        }
    }

    fn peter_gabriel_groups() -> RemoteGroups {
        // A representative Qobuz reply, trimmed to the fields the ranker reads:
        // the two albums and a handful of groups that all contain "o" or "i".
        RemoteGroups {
            albums: vec![
                album("o\\i", "o\\i", "Peter Gabriel", 0, Some(0)),
                album("i/o", "i/o", "Peter Gabriel", 1, Some(1)),
            ],
            artists: vec![artist("pg", "Peter Gabriel", 0, Some(2))],
            tracks: vec![
                track("t1", "Into Orbit Over Ohio", "The O Band", 0),
                track("t2", "I Owe It All", "Peter Gabriel", 1),
            ],
            ..Default::default()
        }
    }

    /// The target case: both spellings of the new album reach the same normal
    /// form, and the album is the top result — not a track full of o/i words.
    #[test]
    fn o_slash_i_and_o_backslash_i_find_the_backslash_album() {
        let groups = peter_gabriel_groups();
        for query in ["o/i", "o\\i", "o i"] {
            let page = rank(query, &[], &groups);
            let top = page.top.expect("a top result");
            assert_eq!(top.kind(), Kind::Album, "query {query}");
            assert_eq!(top.title(), "o\\i", "query {query}");
        }
    }

    /// "o i" must not let "Into Orbit Over Ohio" outrank the album: one-letter
    /// tokens are not prefix-expanded when they are not the whole query.
    #[test]
    fn short_tokens_do_not_prefix_expand() {
        let groups = peter_gabriel_groups();
        let page = rank("o i", &[], &groups);
        assert_eq!(page.top.as_ref().map(|r| r.title()), Some("o\\i"));
        let ohio = page
            .tracks
            .iter()
            .find(|r| r.title() == "Into Orbit Over Ohio");
        assert!(
            ohio.is_none(),
            "o/i words must not match a one-letter token by prefix"
        );
    }

    /// The 2023 album wins its own spelling.
    #[test]
    fn i_slash_o_finds_the_slash_album() {
        let groups = peter_gabriel_groups();
        let page = rank("i/o", &[], &groups);
        assert_eq!(page.top.as_ref().map(|r| r.title()), Some("i/o"));
    }

    /// A performer is the top result for their own name, over an album that
    /// happens to be called the same thing.
    #[test]
    fn a_person_is_the_top_result_for_their_name() {
        let groups = peter_gabriel_groups();
        let page = rank("peter gabriel", &[], &groups);
        assert_eq!(page.top.as_ref().map(|r| r.kind()), Some(Kind::Artist));
        assert_eq!(page.top.as_ref().map(|r| r.title()), Some("Peter Gabriel"));
    }

    /// A library copy wins over the same record as a remote suggestion and is
    /// badged "in library".
    #[test]
    fn a_library_copy_wins_and_is_badged() {
        let mut groups = peter_gabriel_groups();
        let mut lib_album = album("i/o", "i/o", "Peter Gabriel", 0, None);
        lib_album.in_library = true;
        lib_album.library_id = Some(7);
        let page = rank("i/o", &[lib_album], &groups);
        let album = page
            .albums
            .iter()
            .find(|r| r.candidate.id == "i/o")
            .expect("the album is on the page");
        assert!(album.in_library());
        assert_eq!(album.candidate.library_id, Some(7));
        assert_eq!(
            page.albums
                .iter()
                .filter(|r| r.candidate.id == "i/o")
                .count(),
            1,
            "the remote copy is de-duplicated"
        );
        groups.albums.clear();
    }

    /// A library row the local index kept is still shown when only one word of
    /// a two-word query matches it, low on the page — the move to one page does
    /// not make the library search narrower than it was. A remote row gets no
    /// such floor.
    #[test]
    fn a_library_partial_match_stays_on_the_page_low() {
        let lib = Candidate {
            kind: Kind::Track,
            id: "t1".into(),
            title: "Peter's Theme".into(),
            in_library: true,
            library_id: Some(0),
            ..Default::default()
        };
        assert!(quality_of("peter gabriel", &lib) > 0.0, "quality {}", quality_of("peter gabriel", &lib));
        let page = rank("peter gabriel", &[lib.clone()], &RemoteGroups::default());
        assert_eq!(page.tracks.len(), 1);
        assert!(page.tracks[0].quality < 0.3);
        assert!(page.top.is_none(), "a partial is not the top result");
        let remote = RemoteGroups {
            tracks: vec![Candidate { in_library: false, library_id: None, ..lib }],
            ..Default::default()
        };
        let page = rank("peter gabriel", &[], &remote);
        assert!(page.tracks.is_empty(), "a remote partial is not a result");
    }

    /// Every group of the reply is merged, and stories are carried through last.
    #[test]
    fn every_group_is_merged_and_stories_stay_last() {
        let mut groups = peter_gabriel_groups();
        groups.playlists.push(Candidate {
            kind: Kind::Playlist,
            id: "p1".into(),
            title: "Peter Gabriel Radio".into(),
            group_pos: Some(0),
            ..Default::default()
        });
        groups.stories.push(Story {
            id: "s1".into(),
            title: "Peter Gabriel returns".into(),
            ..Default::default()
        });
        let page = rank("peter gabriel", &[], &groups);
        assert!(!page.tracks.is_empty());
        assert!(!page.albums.is_empty());
        assert!(!page.artists.is_empty());
        assert!(!page.playlists.is_empty());
        assert_eq!(page.stories.len(), 1);
    }

    /// The trailing-release wording does not hide an otherwise exact album.
    #[test]
    fn a_trailing_remaster_still_counts_as_the_album() {
        let groups = RemoteGroups {
            albums: vec![album("x", "So (2012 Remaster)", "Peter Gabriel", 0, None)],
            ..Default::default()
        };
        let page = rank("so", &[], &groups);
        assert_eq!(
            page.top.as_ref().map(|r| r.title()),
            Some("So (2012 Remaster)")
        );
        assert!((page.top.unwrap().quality - 0.95).abs() < f32::EPSILON);
    }
}
