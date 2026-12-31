//! Writes a backup as the apps make it, for the test of the Samsung app, which has to read it:
//! `cargo run -p ipanatv-core --example backup -- <link of a playlist> <key of a film in it> <file>`
//! The film is left at 5 of 10 minutes. The password is "a good password".
use ipanatv_core::{accounts::Account, library::Library, store::Watched, sync};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [link, film, file] = &args[..] else { panic!("Usage: backup <link> <key of a film> <file>") };
    let account = Account { id: "phone".into(), name: "From the phone".into(), link: link.clone(), ..Default::default() };
    let mut lib = Library { account: account.clone(), ..Default::default() };
    lib.settings.accounts.push(account);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("the time").as_secs() as i64;
    lib.history.record(Watched { key: format!("phone/{film}"), title: "A film".into(), position: 300_000, length: 600_000, last: now, ..Default::default() });
    std::fs::write(file, sync::backup(&lib, "a good password", true).expect("a backup")).expect("the file");
}
