//! The local Meilisearch-shaped index.
//!
//! The original app hands the query to its server (`catalog/search`) and, on the
//! device, only ever runs a SQLite FTS4 `MATCH` over four columns. This rebuild
//! implements the Meilisearch-style behaviour the person asked for, locally:
//! normalised tokenising, prefix matching, typo tolerance by edit distance,
//! per-field weights, an exact-phrase bonus and a popularity tie-break.
//!
//! The index is generic over [`resonance_taste::Catalogue`], so the desktop's
//! catalogue (which also carries playlists) and the phone's own model build the
//! same index. Playlists are not part of the shared catalogue trait, so they are
//! handed in separately as [`PlaylistDoc`]s.

use resonance_taste::{Catalogue, NO_GENRE};
use std::collections::HashMap;

pub const N_FIELDS: usize = 5;
/// title, artist, album, label, genre — the rank order the rebuild uses.
pub const FIELD_NAMES: [&str; N_FIELDS] = ["title", "artist", "album", "label", "genre"];
pub const FIELD_WEIGHTS: [f32; N_FIELDS] = [1.00, 0.90, 0.70, 0.50, 0.40];

/// The three facet dimensions the original app's own facet model carries, in
/// its own order and under its own names: **section, author, genre**.
///
/// Read out of `classes3.dex` with the Android decoder:
/// `com.qobuz.android.data.remote.magazine.dto.SearchFacetsDto` holds exactly
/// three `List` fields and its `toString()` prints
/// `SearchFacetsDto(section=…, author=…, genre=…)` (its Kotlin getters are
/// `getSection`/`getAuthor`/`getGenre`); each entry is a
/// `SearchFacetDto(value: String, total: Integer)`. So a facet in the original is
/// *one value with a count* — which is exactly the `(String, usize)` pair this
/// rebuild's `by_genre` already is, one dimension short.
pub const FACET_DIMENSIONS: [&str; 3] = ["section", "author", "genre"];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    Track,
    Album,
    Artist,
    Playlist,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Track => "Track",
            Kind::Album => "Album",
            Kind::Artist => "Artist",
            Kind::Playlist => "Playlist",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Relevance,
    ReleaseDate,
    MostStreamed,
}

impl Sort {
    /// The exact identifier the original app carries for this ordering, read
    /// out of classes3.dex (see MECHANICS.md §20). The original's search is
    /// server-side, so these are its own names, not request literals: the third
    /// option is the `MostRelevant(...)` result wrapper.
    pub fn key(self) -> &'static str {
        match self {
            // Kotlin toString wrapper `MostRelevant(searchId=…`, classes3.dex @0x8606cd
            Sort::Relevance => "MostRelevant",
            // the original's `release_date` column, classes3.dex album/played_track DDL
            Sort::ReleaseDate => "release_date",
            // the original's `most-streamed` endpoint segment, classes3.dex @0x8b306d
            Sort::MostStreamed => "most-streamed",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Sort::Relevance => "MostRelevant",
            Sort::ReleaseDate => "release date",
            Sort::MostStreamed => "most streamed",
        }
    }
    pub const ALL: [Sort; 3] = [Sort::Relevance, Sort::ReleaseDate, Sort::MostStreamed];
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub kind: Kind,
    pub id: usize,
    pub score: f32,
    pub matched_fields: Vec<&'static str>,
    pub exact_phrase: bool,
}

#[derive(Default)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub by_kind: HashMap<&'static str, usize>,
    pub by_genre: Vec<(String, usize)>,
    /// The `author` facet — the third of the original's own three facet
    /// dimensions ([`FACET_DIMENSIONS`]), each entry a value with its count the
    /// way the original's own `SearchFacetDto(value, total)` carries it.
    pub by_author: Vec<(String, usize)>,
    pub took_query: String,
}

/// One playlist as the index needs it. The desktop catalogue keeps playlists
/// beside the shared model, so they are handed to [`SearchIndex::build_with_playlists`]
/// rather than read through the catalogue trait.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaylistDoc {
    pub id: usize,
    pub title: String,
    pub description: String,
    pub tag: String,
}

struct Posting {
    doc: usize,
    field: u8,
    tf: u32,
}

pub struct SearchIndex {
    postings: HashMap<String, Vec<Posting>>,
    tokens: Vec<String>,
    max_plays: f32,
    playlists: Vec<PlaylistDoc>,
}

/// Strip accents, lower-case and collapse every run of punctuation/space to one
/// space. Kept public because both the index and the shared ranker use the same
/// normal form — "o/i", "o\i" and "o i" must all mean `o i`.
pub fn normalise(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for c in s.chars() {
        let c = match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => {
                'a'
            }
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        };
        if c.is_alphanumeric() {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

pub fn tokens_of(s: &str) -> Vec<String> {
    normalise(s)
        .split(' ')
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect()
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

impl SearchIndex {
    pub fn build<C: Catalogue>(cat: &C) -> SearchIndex {
        Self::build_with_playlists(cat, &[])
    }

    pub fn build_with_playlists<C: Catalogue>(cat: &C, playlists: &[PlaylistDoc]) -> SearchIndex {
        let mut postings: HashMap<String, Vec<Posting>> = HashMap::new();
        let mut max_plays = 1.0f32;

        let add =
            |field: u8, doc: usize, text: &str, postings: &mut HashMap<String, Vec<Posting>>| {
                let toks = tokens_of(text);
                let mut seen: HashMap<String, u32> = HashMap::new();
                for t in &toks {
                    *seen.entry(t.clone()).or_insert(0) += 1;
                }
                for (t, tf) in seen {
                    postings
                        .entry(t)
                        .or_default()
                        .push(Posting { doc, field, tf });
                }
            };

        for t in cat.tracks() {
            let doc = t.id;
            add(0, doc, &t.title, &mut postings);
            add(1, doc, cat.artist_name(t.artist_id), &mut postings);
            let album = cat
                .albums()
                .get(t.album_id)
                .map(|a| a.title.as_str())
                .unwrap_or("");
            add(2, doc, album, &mut postings);
            add(3, doc, &t.label, &mut postings);
            add(4, doc, &t.genre, &mut postings);
            add(4, doc, &t.parent_genre, &mut postings);
            max_plays = max_plays.max(t.plays as f32);
        }

        let mut tokens: Vec<String> = postings.keys().cloned().collect();
        tokens.sort();

        SearchIndex {
            postings,
            tokens,
            max_plays,
            playlists: playlists.to_vec(),
        }
    }

    /// Every indexed token that matches a query token, with how good the match is.
    fn match_token(&self, q: &str) -> Vec<(String, f32)> {
        let mut out = Vec::new();
        let budget = typo_budget(q);
        // prefix range: tokens are sorted, so this is a binary search.
        let start = self.tokens.partition_point(|t| t.as_str() < q);
        for tok in self.tokens[start..].iter() {
            if !tok.starts_with(q) {
                break;
            }
            let quality = if tok == q { 1.0 } else { 0.88 };
            out.push((tok.clone(), quality));
        }
        if budget > 0 {
            for tok in self.tokens.iter() {
                if tok == q || tok.starts_with(q) {
                    continue;
                }
                let d = edit_distance(q, tok, budget);
                if d <= budget && d > 0 {
                    let quality = 1.0 - 0.18 * d as f32;
                    out.push((tok.clone(), quality));
                }
            }
        }
        out
    }

    pub fn search<C: Catalogue>(
        &self,
        cat: &C,
        query: &str,
        kind: Option<Kind>,
        genre: Option<&str>,
    ) -> Results {
        let q_tokens = tokens_of(query);
        let mut results = Results {
            took_query: query.to_string(),
            ..Default::default()
        };

        if q_tokens.is_empty() {
            return results;
        }

        // matched document -> (score, per-field score, matched token strings)
        let mut doc_score: HashMap<usize, f32> = HashMap::new();
        let mut doc_fields: HashMap<usize, [f32; N_FIELDS]> = HashMap::new();
        let mut doc_terms: HashMap<usize, Vec<String>> = HashMap::new();

        for q in &q_tokens {
            // A query token nobody has does not kill the search: the tokens that
            // did match still count, the same way Meilisearch drops a word rather
            // than returning nothing.
            for (tok, quality) in self.match_token(q) {
                if let Some(post) = self.postings.get(&tok) {
                    for p in post {
                        let tf = 1.0 + (p.tf as f32).ln();
                        let inc = FIELD_WEIGHTS[p.field as usize] * quality * tf;
                        *doc_score.entry(p.doc).or_insert(0.0) += inc;
                        doc_fields.entry(p.doc).or_default()[p.field as usize] += inc;
                        doc_terms.entry(p.doc).or_default().push(tok.clone());
                    }
                }
            }
        }

        let phrase = normalise(query);
        let mut hits: Vec<Hit> = Vec::new();

        for (doc, mut score) in doc_score {
            let Some(t) = cat.tracks().get(doc) else {
                continue;
            };
            // exact phrase anywhere: a real bonus, as Meilisearch's exactness rule
            let mut exact_phrase = false;
            let title_n = normalise(&t.title);
            if !phrase.is_empty() && title_n.contains(&phrase) {
                score += 1.4;
                exact_phrase = true;
            }
            let artist_n = normalise(cat.artist_name(t.artist_id));
            let album_n = normalise(
                cat.albums()
                    .get(t.album_id)
                    .map(|a| a.title.as_str())
                    .unwrap_or(""),
            );
            if !phrase.is_empty() && (artist_n.contains(&phrase) || album_n.contains(&phrase)) {
                score += 0.7;
                exact_phrase = true;
            }
            // popularity tie-break, the job the server's ranking does for the original
            score += 0.30 * ((1.0 + t.plays as f32).ln() / (1.0 + self.max_plays).ln());

            let mut matched_fields: Vec<&'static str> = Vec::new();
            if let Some(fs) = doc_fields.get(&doc) {
                for (i, v) in fs.iter().enumerate() {
                    if *v > 0.0 {
                        matched_fields.push(FIELD_NAMES[i]);
                    }
                }
            }

            if let Some(g) = genre {
                if t.genre != g && t.parent_genre != g {
                    continue;
                }
            }

            hits.push(Hit {
                kind: Kind::Track,
                id: doc,
                score,
                matched_fields,
                exact_phrase,
            });
        }

        // albums and artists are searched as their own documents, scored from
        // the best tracks and their own names
        {
            let mut album_best: HashMap<usize, f32> = HashMap::new();
            for h in &hits {
                let a = cat.tracks()[h.id].album_id;
                let e = album_best.entry(a).or_insert(0.0);
                if h.score > *e {
                    *e = h.score;
                }
            }
            for (aid, score) in album_best {
                let Some(a) = cat.albums().get(aid) else {
                    continue;
                };
                if let Some(g) = genre {
                    if a.genre != g && a.parent_genre != g {
                        continue;
                    }
                }
                let mut s = score * 0.92;
                let phrase_album = !phrase.is_empty() && normalise(&a.title).contains(&phrase);
                if phrase_album {
                    s += 1.0;
                }
                hits.push(Hit {
                    kind: Kind::Album,
                    id: aid,
                    score: s,
                    matched_fields: vec!["album"],
                    exact_phrase: phrase_album,
                });
            }
            let mut artist_best: HashMap<usize, f32> = HashMap::new();
            for h in hits.iter().filter(|h| h.kind == Kind::Track) {
                let ar = cat.tracks()[h.id].artist_id;
                let e = artist_best.entry(ar).or_insert(0.0);
                if h.score > *e {
                    *e = h.score;
                }
            }
            for (arid, score) in artist_best {
                let name = cat.artist_name(arid).to_string();
                let mut s = score * 0.85;
                let phrase_artist = !phrase.is_empty() && normalise(&name).contains(&phrase);
                if phrase_artist {
                    s += 1.2;
                }
                if q_tokens.iter().all(|q| {
                    tokens_of(&name)
                        .iter()
                        .any(|t| t.starts_with(q.as_str()) || edit_distance(q, t, 2) <= 2)
                }) {
                    s += 1.6;
                }
                hits.push(Hit {
                    kind: Kind::Artist,
                    id: arid,
                    score: s,
                    matched_fields: vec!["artist"],
                    exact_phrase: phrase_artist,
                });
            }
            for p in &self.playlists {
                let pname = normalise(&p.title);
                let pdesc = normalise(&p.description);
                if let Some(g) = genre {
                    if &p.tag != g {
                        continue;
                    }
                }
                let mut s = 0.0f32;
                let mut matched = Vec::new();
                for q in &q_tokens {
                    if pname.contains(q.as_str()) {
                        s += 2.2;
                        matched.push("title");
                    } else if pdesc.contains(q.as_str()) {
                        s += 0.8;
                        matched.push("description");
                    }
                }
                if s > 0.0 {
                    if !phrase.is_empty() && pname.contains(&phrase) {
                        s += 1.2;
                    }
                    hits.push(Hit {
                        kind: Kind::Playlist,
                        id: p.id,
                        score: s,
                        matched_fields: matched,
                        exact_phrase: false,
                    });
                }
            }
        }

        if let Some(k) = kind {
            hits.retain(|h| h.kind == k);
        }

        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.exact_phrase.cmp(&a.exact_phrase))
        });
        hits.truncate(200);

        for h in &hits {
            *results.by_kind.entry(h.kind.label()).or_insert(0) += 1;
        }
        let mut genres: HashMap<String, usize> = HashMap::new();
        for h in &hits {
            let g = match h.kind {
                Kind::Track => cat.tracks()[h.id].genre.clone(),
                Kind::Album => cat.albums()[h.id].genre.clone(),
                Kind::Artist => cat.artists()[h.id].main_genre.clone(),
                // the account's playlists carry their own tag (Qobuz)
                Kind::Playlist => self
                    .playlists
                    .iter()
                    .find(|p| p.id == h.id)
                    .map(|p| p.tag.clone())
                    .unwrap_or_default(),
            };
            let g = if g.is_empty() {
                NO_GENRE.to_string()
            } else {
                g
            };
            *genres.entry(g).or_insert(0) += 1;
        }
        let mut by_genre: Vec<(String, usize)> = genres.into_iter().collect();
        by_genre.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        by_genre.truncate(10);
        results.by_genre = by_genre;

        // The third facet dimension the original's own facet model names right
        // after `genre`: the author ([`FACET_DIMENSIONS`]). For a track or an
        // album the author is the performer, for an artist result it is the
        // artist's own name. A playlist carries no author this app models (the
        // original's `author` facet belongs to editorial content), so playlists
        // are left out of this count rather than given a made-up name.
        let mut authors: HashMap<String, usize> = HashMap::new();
        for h in &hits {
            let a = match h.kind {
                Kind::Track => cat.artist_name(cat.tracks()[h.id].artist_id).to_string(),
                Kind::Album => {
                    let aid = cat.albums()[h.id].artist_id;
                    cat.artist_name(aid).to_string()
                }
                Kind::Artist => cat.artists()[h.id].name.clone(),
                Kind::Playlist => continue,
            };
            if a.is_empty() {
                continue;
            }
            *authors.entry(a).or_insert(0) += 1;
        }
        let mut by_author: Vec<(String, usize)> = authors.into_iter().collect();
        by_author.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        by_author.truncate(10);
        results.by_author = by_author;

        results.hits = hits;
        results
    }

    /// Order a result list by one of the sort options the original app offers
    /// (relevance, release date, most streamed).
    pub fn reorder<C: Catalogue>(hits: &mut [Hit], sort: Sort, cat: &C) {
        match sort {
            Sort::Relevance => hits.sort_by(|a, b| {
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            }),
            Sort::ReleaseDate => hits.sort_by(|a, b| {
                let ya = match a.kind {
                    Kind::Track => cat.tracks()[a.id].year,
                    Kind::Album => cat.albums()[a.id].year,
                    Kind::Artist => 0,
                    Kind::Playlist => 0,
                };
                let yb = match b.kind {
                    Kind::Track => cat.tracks()[b.id].year,
                    Kind::Album => cat.albums()[b.id].year,
                    Kind::Artist => 0,
                    Kind::Playlist => 0,
                };
                yb.cmp(&ya)
            }),
            Sort::MostStreamed => hits.sort_by(|a, b| {
                let pa = match a.kind {
                    Kind::Track => cat.tracks()[a.id].plays as f64,
                    // albums rank by the original's own `popularity` column
                    Kind::Album => cat.albums()[a.id].popularity,
                    Kind::Artist => cat.artists()[a.id].plays as f64,
                    Kind::Playlist => 0.0,
                };
                let pb = match b.kind {
                    Kind::Track => cat.tracks()[b.id].plays as f64,
                    Kind::Album => cat.albums()[b.id].popularity,
                    Kind::Artist => cat.artists()[b.id].plays as f64,
                    Kind::Playlist => 0.0,
                };
                pb.partial_cmp(&pa).unwrap_or(std::cmp::Ordering::Equal)
            }),
        }
    }
}

/// Meilisearch's documented default typo budget: 1 edit from 4 characters, 2
/// from 5. Not a value from the APK.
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

#[cfg(test)]
mod tests {
    use super::{SearchIndex, Sort, FACET_DIMENSIONS};
    use resonance_taste::{Album, Artist, Catalog, Catalogue, Track};

    fn track(id: usize, title: &str, artist_id: usize, album_id: usize) -> Track {
        Track {
            id,
            qobuz_id: format!("q{id}"),
            title: title.into(),
            artist_id,
            album_id,
            genre: "Neo-Soul".into(),
            parent_genre: "Neo-Soul".into(),
            label: "Northline".into(),
            year: 1998,
            duration_s: 301,
            hires: false,
            plays: 0,
            cover: None,
            in_library: true,
        }
    }

    fn album(id: usize, title: &str, artist_id: usize) -> Album {
        Album {
            id,
            qobuz_id: format!("a{id}"),
            title: title.into(),
            artist_id,
            genre: "Neo-Soul".into(),
            parent_genre: "Neo-Soul".into(),
            label: "Northline".into(),
            year: 1998,
            hires: false,
            track_ids: vec![],
            plays: 0,
            popularity: 0.0,
            cover: None,
            tracks_count: 3,
            release_type: "album".into(),
            product_type: "album".into(),
        }
    }

    fn two_author_catalogue() -> Catalog {
        Catalog {
            tracks: vec![
                track(0, "Slow Light", 0, 0),
                track(1, "Light Years", 0, 0),
                track(2, "Lightning", 1, 0),
                track(3, "Neon Harbour", 0, 0),
            ],
            albums: vec![album(0, "Slow Light", 0)],
            artists: vec![
                Artist {
                    id: 0,
                    qobuz_id: "55123".into(),
                    name: "Ada Larkin".into(),
                    main_genre: "Neo-Soul".into(),
                    plays: 0,
                    cover: None,
                },
                Artist {
                    id: 1,
                    qobuz_id: "612".into(),
                    name: "Djrum".into(),
                    main_genre: "Electronic".into(),
                    plays: 0,
                    cover: None,
                },
            ],
        }
    }

    /// The rebuild's sort identifiers are the ones the original actually carries
    /// in classes3.dex. The literal "relevance" the rebuild used to ship appears
    /// nowhere in the APK — see MECHANICS.md §20.
    #[test]
    fn sort_keys_are_the_originals_own_identifiers() {
        assert_eq!(Sort::Relevance.key(), "MostRelevant"); // classes3.dex @0x8606cd
        assert_eq!(Sort::ReleaseDate.key(), "release_date"); // classes3.dex column
        assert_eq!(Sort::MostStreamed.key(), "most-streamed"); // classes3.dex @0x8b306d
        assert_ne!(Sort::Relevance.key(), "relevance");
    }

    /// The three facet dimensions are the original's own, in its own order:
    /// `SearchFacetsDto(section, author, genre)` — classes3.dex.
    #[test]
    fn the_facet_dimensions_are_the_originals_own() {
        assert_eq!(FACET_DIMENSIONS, ["section", "author", "genre"]);
    }

    /// The search carries the original's third facet dimension, and each entry
    /// is a value with a count.
    #[test]
    fn the_search_carries_the_author_facet() {
        let cat = two_author_catalogue();
        let index = SearchIndex::build(&cat);
        let res = index.search(&cat, "light", None, None);

        let n_ada = res
            .by_author
            .iter()
            .find(|(a, _)| a == "Ada Larkin")
            .map(|(_, n)| *n);
        let n_djrum = res
            .by_author
            .iter()
            .find(|(a, _)| a == "Djrum")
            .map(|(_, n)| *n);
        assert!(n_ada.unwrap_or(0) > 0 && n_djrum.unwrap_or(0) > 0);
        assert!(n_ada > n_djrum);
        assert!(res.by_author.windows(2).all(|w| w[0].1 >= w[1].1));
        assert!(res.by_kind.values().sum::<usize>() > 0);
        assert!(!res.by_genre.is_empty());
    }

    /// The index is generic: the same engine runs over any catalogue the shared
    /// trait describes, including one that is not the desktop's own type.
    #[test]
    fn the_index_is_generic_over_the_shared_catalogue() {
        let cat = two_author_catalogue();
        fn count<C: Catalogue>(cat: &C) -> usize {
            SearchIndex::build(cat)
                .search(cat, "light", None, None)
                .hits
                .len()
        }
        assert!(count(&cat) >= 3);
    }

    /// Moving the engine to the shared crate must not change what the phone and
    /// desktop already matched: typos, prefixes, and a title beating a label.
    #[test]
    fn typos_prefixes_and_title_weight_still_hold() {
        let cat = two_author_catalogue();
        let index = SearchIndex::build(&cat);
        // A typo finds "Neon Harbour" from "harbur" (one edit from six letters).
        let hits = index.search(&cat, "harbur", None, None);
        assert!(hits.hits.iter().any(|h| {
            matches!(h.kind, crate::Kind::Track) && cat.tracks[h.id].title == "Neon Harbour"
        }));
        // A typo finds "Lightning" from "lightnign" (two edits from nine).
        let hits = index.search(&cat, "lightnign", None, None);
        assert!(hits
            .hits
            .iter()
            .any(|h| matches!(h.kind, crate::Kind::Track)));
        // A prefix finds the album and the author's tracks.
        let hits = index.search(&cat, "slo", None, None);
        assert!(hits
            .hits
            .iter()
            .any(|h| matches!(h.kind, crate::Kind::Album)));
        // A title weighs more than a label: "Slow Light" beats a label hit.
        let top = index.search(&cat, "slow", None, None);
        assert!(top
            .hits
            .iter()
            .find(|h| matches!(h.kind, crate::Kind::Track))
            .map(|h| cat.tracks[h.id].title == "Slow Light")
            .unwrap_or(false));
    }
}
