//! Sorting and filtering the list.
use crate::data;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    #[default]
    Playlist,
    Name,
    Added,
    Year,
    Watched,
}

impl Sort {
    pub const EVERY: [Sort; 5] = [Sort::Playlist, Sort::Name, Sort::Added, Sort::Year, Sort::Watched];
    pub fn name(self) -> &'static str {
        ["Playlist order", "Name", "Added", "Year", "Last watched"][self as usize]
    }
    /// What the two directions mean, going up and going down.
    pub fn directions(self) -> [&'static str; 2] {
        match self {
            Sort::Playlist => ["As in the playlist", "Reversed"],
            Sort::Name => ["A to Z", "Z to A"],
            _ => ["Oldest first", "Newest first"],
        }
    }
    /// The direction one usually wants.
    pub fn usually_down(self) -> bool {
        matches!(self, Sort::Added | Sort::Year | Sort::Watched)
    }
}

/// The order of favourite films and series. Favourite channels are always as the user has moved them.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Loved {
    #[default]
    Added,
    Watched,
    Name,
    Own,
}

impl Loved {
    pub const EVERY: [Loved; 4] = [Loved::Added, Loved::Watched, Loved::Name, Loved::Own];
    pub fn name(self) -> &'static str {
        ["Added last", "Watched last", "A to Z", "My own order"][self as usize]
    }
    /// Whether what goes on with new episodes comes before the others.
    pub fn news_first(self) -> bool {
        matches!(self, Loved::Added | Loved::Watched)
    }
}

/// The order of the categories.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    /// As the user has moved them, and the others as in the playlist.
    #[default]
    Own,
    Playlist,
    Name,
    Reversed,
    Most,
}

impl Order {
    pub const EVERY: [Order; 5] = [Order::Own, Order::Playlist, Order::Name, Order::Reversed, Order::Most];
    pub fn name(self) -> &'static str {
        ["My own order", "Playlist order", "A to Z", "Z to A", "Most titles first"][self as usize]
    }

    /// A name as it is sorted: numbers by their size, and signs before the name do not count.
    pub fn key(search: &str) -> (Vec<(u64, String)>, String) {
        let mut parts = vec![];
        let mut rest = search.trim_start_matches(|c: char| !c.is_alphanumeric());
        while !rest.is_empty() {
            let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            // A part without a number comes after one with it.
            let number = if digits > 0 { rest[..digits].parse().unwrap_or(u64::MAX - 1) } else { u64::MAX };
            rest = &rest[digits..];
            let text = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
            parts.push((number, rest[..text].to_string()));
            rest = &rest[text..];
        }
        (parts, search.into())
    }
}

/// Sorts by a value that some lack. Those always come last.
pub fn sort<T: Copy, K: Ord>(rows: &mut [T], down: bool, key: impl Fn(&T) -> Option<K>) {
    let mut keyed: Vec<(Option<K>, T)> = rows.iter().map(|r| (key(r), *r)).collect();
    keyed.sort_by(|(a, _), (b, _)| match (a, b) {
        (Some(a), Some(b)) => if down { b.cmp(a) } else { a.cmp(b) },
        (a, b) => a.is_none().cmp(&b.is_none()),
    });
    for (row, (_, value)) in rows.iter_mut().zip(keyed) {
        *row = value;
    }
}

/// Providers number titles as they add them, and the address ends with that number.
pub fn number(url: &str) -> Option<u64> {
    let file = url.split(['?', '#']).next()?.rsplit('/').next()?;
    file.split('.').next()?.parse().ok()
}

/// The year in "Film (2024)", or at the end of a title.
pub fn year(title: &str) -> Option<u16> {
    let fits = |s: &str| s.parse::<u16>().ok().filter(|y| s.len() == 4 && (1900..2100).contains(y));
    let inside = title.split(['(', '[']).skip(1).filter_map(|p| fits(p.split([')', ']']).next()?.trim())).last();
    inside.or_else(|| data::without_quality(title).rsplit_once(' ').and_then(|(name, y)| fits(y).filter(|_| !name.trim().is_empty())))
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Only {
    #[default]
    Everything,
    New,
    Uhd,
}

impl Only {
    pub const EVERY: [Only; 3] = [Only::Everything, Only::New, Only::Uhd];
    pub fn name(self) -> &'static str {
        ["Everything", "Not watched", "4K"][self as usize]
    }
}
