//! Lets Windows wake the computer for planned recordings and for reminders, and open the app for them. Each is a task of the
//! user's own in the Task Scheduler, without administrator rights. It holds times only: not what is
//! recorded, and nothing of the playlist.
use crate::when;
use std::path::Path;
use std::sync::Mutex;

/// The app is started with this then.
pub const RECORDING: &str = "--recording";
/// Or with this, for a programme that the user wants to be told about.
pub const REMINDER: &str = "--reminder";

/// What Windows is asked for.
#[derive(Clone, Copy, PartialEq)]
pub enum For {
    Recordings,
    Reminders,
}

impl For {
    /// Its name in the Task Scheduler, what the app is started with, and what it says there.
    fn names(self) -> (&'static str, &'static str, &'static str) {
        match self {
            For::Recordings => ("IPanaTV recordings", RECORDING, "Wakes the computer for recordings that were planned in IPanaTV."),
            For::Reminders => ("IPanaTV reminders", REMINDER, "Opens IPanaTV before programmes that you want to be reminded of."),
        }
    }
}

/// Windows allows no more than 48 times in one task.
const MOST: usize = 40;

/// For the recordings and for the reminders.
static WANTED: Mutex<[Option<Vec<(i64, i64)>>; 2]> = Mutex::new([None, None]);
static BUSY: Mutex<()> = Mutex::new(());
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

/// Wakes the computer at the first of each two times, or as soon as it can be until the second. This
/// replaces what was set before. Returns at once.
pub fn set(what: For, times: Vec<(i64, i64)>) {
    // Data in a place of its own is for trials, and those must not wake anybody.
    if std::env::var_os("IPANATV_DATA").is_some() {
        return;
    }
    WANTED.lock().unwrap()[what as usize] = Some(times);
    std::thread::spawn(move || {
        let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        // Only the newest counts.
        let Some(times) = WANTED.lock().unwrap()[what as usize].take() else { return };
        let done = std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe| tell(what.names().0, what, &exe, &times));
        if let Err(why) = done {
            *PROBLEM.lock().unwrap() = Some(why);
        }
    });
}

pub fn take_problem() -> Option<String> {
    PROBLEM.lock().unwrap().take()
}

fn schtasks(args: &[&str]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let root = std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into());
    let out = std::process::Command::new(Path::new(&root).join("System32").join("schtasks.exe")).args(args).creation_flags(NO_WINDOW).output().map_err(|e| e.to_string())?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).split_whitespace().collect::<Vec<_>>().join(" ");
    if out.status.success() { Ok(text(&out.stdout)) } else { Err(Some(text(&out.stderr)).filter(|t| !t.is_empty()).unwrap_or("Windows refused it".into())) }
}

fn tell(task: &str, what: For, exe: &Path, times: &[(i64, i64)]) -> Result<(), String> {
    if times.is_empty() {
        // It is gone already if its last time has passed.
        let _ = schtasks(&["/delete", "/f", "/tn", task]);
        return Ok(());
    }
    let file = std::env::temp_dir().join(format!("ipanatv-{}-{}.xml", std::process::id(), what as u8));
    let text: Vec<u8> = [0xfeff].into_iter().chain(describe(what, exe, times).encode_utf16()).flat_map(u16::to_le_bytes).collect();
    std::fs::write(&file, text).map_err(|e| e.to_string())?;
    let done = schtasks(&["/create", "/f", "/tn", task, "/xml", &file.to_string_lossy()]);
    let _ = std::fs::remove_file(&file);
    done.map(drop)
}

fn describe(what: For, exe: &Path, times: &[(i64, i64)]) -> String {
    let safe = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let clock = |t: i64| when(t, "%Y-%m-%dT%H:%M:%S");
    let each: String = times.iter().take(MOST).map(|(from, to)| format!("<TimeTrigger><StartBoundary>{}</StartBoundary><EndBoundary>{}</EndBoundary><Enabled>true</Enabled></TimeTrigger>", clock(*from), clock(*to))).collect();
    let (_, argument, about) = what.names();
    let name = |v: &str| std::env::var(v).unwrap_or_default();
    let user = format!("{}\\{}", name("USERDOMAIN"), name("USERNAME"));
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\
        <Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\
        <RegistrationInfo><Description>{about}</Description></RegistrationInfo>\
        <Triggers>{each}</Triggers>\
        <Principals><Principal id=\"Author\"><UserId>{}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>\
        <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\
        <StartWhenAvailable>true</StartWhenAvailable><Enabled>true</Enabled><WakeToRun>true</WakeToRun><DeleteExpiredTaskAfter>PT0S</DeleteExpiredTaskAfter><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>5</Priority></Settings>\
        <Actions Context=\"Author\"><Exec><Command>{}</Command><Arguments>{argument}</Arguments></Exec></Actions></Task>",
        safe(&user), safe(&exe.to_string_lossy())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows itself takes the task, tells the same of it, and deletes it. Wine has no such thing.
    #[test]
    fn windows_takes_the_task() {
        if std::env::var_os("WINEPREFIX").is_some() || std::env::var_os("GITHUB_ACTIONS").is_none() {
            return;
        }
        let task = "IPanaTV test";
        let from = crate::now() + 86_400;
        let exe = Path::new("C:\\A & B\\IPanaTV.exe");
        tell(task, For::Reminders, exe, &[(from, from + 3600)]).unwrap();
        assert!(schtasks(&["/query", "/tn", task, "/xml"]).unwrap().contains(REMINDER));
        tell(task, For::Recordings, exe, &[(from, from + 3600), (from + 7200, from + 9000)]).unwrap();
        let told = schtasks(&["/query", "/tn", task, "/xml"]).unwrap();
        for part in ["<WakeToRun>true", "A &amp; B", RECORDING, &when(from, "%Y-%m-%dT%H:%M"), &when(from + 7200, "%Y-%m-%dT%H:%M")] {
            assert!(told.contains(part), "no {part} in {told}");
        }
        // Another time replaces it, and none removes it.
        tell(task, For::Recordings, exe, &[(from + 600, from + 3600)]).unwrap();
        assert!(!schtasks(&["/query", "/tn", task, "/xml"]).unwrap().contains(&when(from + 7200, "%Y-%m-%dT%H:%M")));
        tell(task, For::Recordings, exe, &[]).unwrap();
        assert!(schtasks(&["/query", "/tn", task]).is_err());
    }
}
