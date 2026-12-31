//! Playlists the user has added: an M3U link or file, or an Xtream login.
use crate::data::{self, is_web_link};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Copy, Default, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    M3u,
    Xtream,
    /// A portal for TV boxes: the MAC of a box is in `user`.
    Portal,
}

#[derive(Serialize, Deserialize, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Account {
    /// Stays the same when the login changes, so history and downloads are kept.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// The M3U link or file, or the Xtream server.
    pub link: String,
    pub user: String,
    pub password: String,
    /// Extra TV guide links, separated by spaces.
    pub guide: String,
    /// When the subscription ends, in seconds since 1970. 0 means never, and nothing means not known.
    pub expires: Option<i64>,
    /// How many streams the provider allows at once. 0 if it does not tell.
    pub connections: u32,
    /// What the app calls itself at this provider (the User-Agent), or nothing for its own name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub agent: String,
}

/// How the address of a portal's own guide ends. It is asked for in another way.
pub const GUIDE: &str = "#guide";

/// Undoes `escape`. What is no code stays as it is.
pub fn unescape(text: &str) -> String {
    let (b, mut out, mut n) = (text.as_bytes(), vec![], 0);
    while n < b.len() {
        let code = if b[n] == b'%' { b.get(n + 1..n + 3).and_then(|h| std::str::from_utf8(h).ok()).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|h| u8::from_str_radix(h, 16).ok()) } else { None };
        out.push(code.unwrap_or(b[n]));
        n += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| text.into())
}

pub fn escape(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

impl Account {
    pub fn new(kind: Kind) -> Self {
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        Self { id: format!("{:x}", id as u64), kind, ..Default::default() }
    }

    pub fn title(&self) -> &str {
        if self.name.is_empty() { "Playlist" } else { &self.name }
    }

    pub fn playlist_file(&self) -> PathBuf {
        crate::store::file(&format!("playlist-{}.dat", self.id))
    }
    /// What was found in it, which can be found again.
    pub fn index_file(&self) -> PathBuf {
        crate::store::file(&format!("playlist-{}.index", self.id))
    }
    pub fn guide_file(&self, n: usize) -> PathBuf {
        crate::store::file(&format!("guide-{}-{n}.dat", self.id))
    }
    /// The names of series that only the provider's lists tell.
    pub fn names_file(&self) -> PathBuf {
        crate::store::file(&format!("names-{}.dat", self.id))
    }
    /// The episodes of series that only the provider's own lists tell.
    pub fn episodes_file(&self) -> PathBuf {
        crate::store::file(&format!("episodes-{}.dat", self.id))
    }
    /// How the intros of series sound.
    pub fn intros_file(&self) -> PathBuf {
        crate::store::file(&format!("intros-{}.dat", self.id))
    }
    /// Which channels the provider keeps, and for how long.
    pub fn kept_file(&self) -> PathBuf {
        crate::store::file(&format!("kept-{}.dat", self.id))
    }
    /// The events that were found by what is followed.
    pub fn events_file(&self) -> PathBuf {
        crate::store::file(&format!("events-{}.dat", self.id))
    }
    /// As versions before 1.5.0 kept it.
    pub fn old_guide_file(&self, n: usize) -> PathBuf {
        crate::store::file(&format!("guide-{}-{n}.xml.gz", self.id))
    }

    /// Tidies what was typed. Returns what is wrong, if anything.
    pub fn check(&mut self) -> Result<(), &'static str> {
        for s in [&mut self.name, &mut self.link, &mut self.user, &mut self.password, &mut self.guide, &mut self.agent] {
            *s = s.trim().trim_matches('"').to_string();
        }
        // It goes into a header, which has one line of plain letters.
        self.agent.retain(|c| c == ' ' || c.is_ascii_graphic());
        if self.kind == Kind::Portal {
            if !self.link.is_empty() && !self.link.contains("://") {
                self.link.insert_str(0, "http://");
            }
            self.link = crate::portal::tidy(&self.link);
            if !is_web_link(&self.link) {
                return Err("Type the portal's address, such as http://example.com:8080/c");
            }
            self.user = crate::portal::mac(&self.user).ok_or("A MAC address has twelve characters, such as 00:1A:79:12:34:56.")?;
            // It takes the place of the password in the addresses of titles.
            self.password = "portal".into();
        } else if self.kind == Kind::Xtream {
            if !self.link.is_empty() && !self.link.contains("://") {
                self.link.insert_str(0, "http://");
            }
            for page in ["/get.php", "/player_api.php", "/xmltv.php"] {
                self.link.truncate(self.link.find(page).unwrap_or(self.link.len()));
            }
            self.link.truncate(self.link.trim_end_matches('/').len());
            if !is_web_link(&self.link) {
                return Err("Type the server's address, such as http://example.com:8080");
            }
            if self.user.is_empty() || self.password.is_empty() {
                return Err("Type both the username and the password.");
            }
        } else if !is_web_link(&self.link) && !Path::new(&self.link).is_file() {
            return Err("Type a playlist link that starts with http:// or https://, or choose a file.");
        }
        if self.own_guides().iter().any(|g| !is_web_link(g) && !Path::new(g).is_file()) {
            return Err("Type TV guide links that start with http:// or https://, or choose a file.");
        }
        Ok(())
    }

    fn own_guides(&self) -> Vec<String> {
        if Path::new(&self.guide).is_file() {
            return vec![self.guide.clone()];
        }
        self.guide.split_whitespace().map(str::to_string).collect()
    }

    pub fn playlist_link(&self) -> String {
        match self.kind {
            Kind::M3u => self.link.clone(),
            Kind::Portal => format!("{}/c/", self.link),
            Kind::Xtream => format!("{}/get.php?{}&type=m3u_plus&output=ts", self.link, self.login()),
        }
    }
    fn login(&self) -> String {
        format!("username={}&password={}", escape(&self.user), escape(&self.password))
    }
    pub fn api_link(&self, action: &str) -> String {
        format!("{}/player_api.php?{}&action={action}", self.link, self.login())
    }
    /// Where the provider tells about the subscription. For an M3U link this is known only if the
    /// link itself carries an Xtream login. The login goes to the same server as ever.
    pub fn status_link(&self) -> Option<String> {
        if self.kind == Kind::Xtream {
            return Some(format!("{}/player_api.php?{}", self.link, self.login()));
        }
        if self.kind == Kind::Portal || !is_web_link(&self.link) {
            return None;
        }
        if let Some((server, query)) = self.link.split_once("/get.php?") {
            let part = |name: &str| query.split(['&', '#']).find_map(|p| p.strip_prefix(name)).filter(|v| !v.is_empty());
            return Some(format!("{server}/player_api.php?username={}&password={}", part("username=")?, part("password=")?));
        }
        // The other common form: http://server/playlist/user/password/m3u_plus
        let (server, rest) = self.link.split_once("/playlist/")?;
        let mut parts = rest.split(['/', '?']).filter(|p| !p.is_empty());
        let (user, password, _) = (parts.next()?, parts.next()?, parts.next()?);
        Some(format!("{server}/player_api.php?username={user}&password={password}"))
    }
    /// The same subscription, or the same link, even if the password or the form of the link differ.
    pub fn same_as(&self, other: &Account) -> bool {
        match (self.subscriber(), other.subscriber()) {
            (Some(a), Some(b)) => a == b,
            (None, None) => self.link == other.link,
            _ => false,
        }
    }

    /// The server and the username.
    fn subscriber(&self) -> Option<(String, String)> {
        if self.kind == Kind::Portal {
            return Some((data::host(&self.link).to_lowercase(), self.user.clone()));
        }
        let link = self.status_link()?;
        let name = link.split_once("username=")?.1.split('&').next()?;
        // A name with an @ or a space in it is written in several ways.
        Some((data::host(&link).to_lowercase(), escape(&unescape(name))))
    }
    /// As `who` told it before 1.12.0, if that was something else.
    pub fn old_who(&self) -> Option<String> {
        let link = self.status_link()?;
        let name = link.split_once("username=")?.1.split('&').next()?;
        let old = crate::secret::sha256(format!("{}\n{name}", data::host(&link).to_lowercase()).as_bytes())?;
        (old != self.who()).then_some(old)
    }
    /// Recognises the same subscription on another device without telling what it is.
    pub fn who(&self) -> String {
        let text = self.subscriber().map_or_else(|| self.link.clone(), |(host, user)| format!("{host}\n{user}"));
        crate::secret::sha256(text.as_bytes()).unwrap_or_default()
    }

    pub fn stream_link(&self, section: &str, id: &str, ext: &str) -> String {
        format!("{}/{section}/{}/{}/{id}.{ext}", self.link, escape(&self.user), escape(&self.password))
    }

    /// The user's own guides come first; the provider's fills in the channels they lack.
    pub fn guide_links(&self, in_playlist: &str) -> Vec<String> {
        let mut links = self.own_guides();
        let provider = if self.kind == Kind::Portal { format!("{}{GUIDE}", self.playlist_link()) } else { data::guide_link(in_playlist, &self.playlist_link()) };
        if !provider.is_empty() && !links.contains(&provider) {
            links.push(provider);
        }
        links
    }

    /// True if `link` would hand this login to a server other than the provider's own.
    pub fn leaks(&self, link: &str) -> bool {
        let own = self.playlist_link();
        if data::host(link).eq_ignore_ascii_case(data::host(&own)) {
            return false;
        }
        let query = own.split_once('?').map_or("", |(_, q)| q);
        let in_link = query.split('&').filter_map(|p| p.strip_prefix("username=").or(p.strip_prefix("password=")));
        in_link.chain([self.user.as_str(), self.password.as_str()]).any(|s| s.len() > 3 && link.contains(s))
    }

    /// Removes everything stored for this playlist.
    pub fn delete_files(&self) {
        let _ = std::fs::remove_file(self.playlist_file());
        let _ = std::fs::remove_file(self.index_file());
        let _ = std::fs::remove_file(self.names_file());
        let _ = std::fs::remove_file(self.episodes_file());
        let _ = std::fs::remove_file(self.intros_file());
        let _ = std::fs::remove_file(self.kept_file());
        let _ = std::fs::remove_file(self.events_file());
        for n in 0.. {
            let gone = [self.guide_file(n), self.old_guide_file(n)].map(|f| std::fs::remove_file(f).is_ok());
            if gone == [false; 2] {
                break;
            }
        }
    }
}
