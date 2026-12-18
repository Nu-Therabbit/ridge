//! Listening TCP ports for the ports sheet of the Hardware tool (src/features/ports/). Reads raw facts only; grouping,
//! sorting by the user's choice and the wording are in the page.
//!
//! - Windows: `GetExtendedTcpTable` (TCP_TABLE_OWNER_PID_LISTENER, IPv4 and IPv6); the program from
//!   `QueryFullProcessImageNameW`, its owner from the process token.
//!
//! Ending a process is limited to the user's own. Never PID 0, 1 or 4, Ridge itself, or anything under the Windows
//! folder. On Windows the checks and the kill act on one process handle, so a PID reused in between is never hit.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Listener {
    port: u16,
    /// "127.0.0.1", "::1", "0.0.0.0", "::" or the address of one interface.
    addr: String,
    pid: u32,
    /// Executable name ("node.exe"); empty when the system does not tell.
    name: String,
    path: Option<String>,
    /// "End process" is offered: the user's own program, not part of the system, not Ridge.
    can_end: bool,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum End {
    Ended,
    /// Not allowed, or the system said no.
    Denied,
    /// No longer listening on that port.
    Gone,
}

/// PIDs that stand for the system, not for a program: Idle (0), 1 (never a user program), System (4).
fn system_pid(pid: u32) -> bool {
    matches!(pid, 0 | 1 | 4)
}

/// Is `path` inside `dir` (case-insensitive, either slash)? An empty `dir` matches nothing.
fn inside(path: &str, dir: &str) -> bool {
    let dir = dir.trim_end_matches(['\\', '/']);
    !dir.is_empty() && path.get(..dir.len()).is_some_and(|head| head.eq_ignore_ascii_case(dir)) && path[dir.len()..].starts_with(['\\', '/'])
}

/// Whether the sheet may end this process: the user's own, not the system, not Ridge, not a Windows component.
/// With a Windows folder to check against, a program whose path is unknown cannot be shown to be outside it: no.
fn may_end(pid: u32, own: u32, mine: bool, path: Option<&str>, windows_dir: &str) -> bool {
    mine && !system_pid(pid) && pid != own && !path.is_some_and(|p| inside(p, windows_dir)) && (path.is_some() || windows_dir.is_empty())
}

/// A page can open http://localhost:PORT for loopback and wildcard listeners only: those answer on localhost.
fn answers_on_localhost(addr: IpAddr) -> bool {
    let addr = addr.to_canonical();
    addr.is_loopback() || addr.is_unspecified()
}

/// By port, then PID, then address; the same listener twice is one.
fn finish(mut all: Vec<Listener>) -> Vec<Listener> {
    all.sort_by(|a, b| (a.port, a.pid, &a.addr).cmp(&(b.port, b.pid, &b.addr)));
    all.dedup();
    all
}

#[cfg(windows)]
mod win {
    use std::collections::HashMap;
    use std::sync::OnceLock;

    use windows::core::{HRESULT, PWSTR};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    use windows::Win32::Security::{GetLengthSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, TerminateProcess, PROCESS_ACCESS_RIGHTS,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };

    use super::*;

    /// ERROR_INSUFFICIENT_BUFFER and ERROR_INVALID_PARAMETER (OpenProcess on a PID that does not exist).
    const TOO_SMALL: u32 = 122;
    const NO_SUCH_PID: u32 = 87;

    /// A process or token handle, closed on drop.
    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    impl Handle {
        fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> windows::core::Result<Self> {
            unsafe { OpenProcess(access, false, pid) }.map(Self)
        }

        fn image_path(&self) -> Option<String> {
            let mut buf = [0u16; 2048];
            let mut len = buf.len() as u32;
            unsafe { QueryFullProcessImageNameW(self.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        }

        fn is_mine(&self) -> bool {
            static MINE: OnceLock<Option<Vec<u8>>> = OnceLock::new();
            let mine = MINE.get_or_init(|| user_sid(unsafe { GetCurrentProcess() }));
            mine.is_some() && *mine == user_sid(self.0)
        }
    }

    /// The SID of the user a process runs as, as bytes (two SIDs are equal when their bytes are). None when the token
    /// cannot be read, as for an elevated process of this user: it then counts as not ours.
    fn user_sid(process: HANDLE) -> Option<Vec<u8>> {
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
            let token = Handle(token);
            let mut size = 0u32;
            let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut size);
            // u64 keeps the buffer aligned for TOKEN_USER.
            let mut buf = vec![0u64; (size as usize).div_ceil(8)];
            GetTokenInformation(token.0, TokenUser, Some(buf.as_mut_ptr().cast()), size, &mut size).ok()?;
            let sid = (*(buf.as_ptr() as *const TOKEN_USER)).User.Sid;
            Some(std::slice::from_raw_parts(sid.0 as *const u8, GetLengthSid(sid) as usize).to_vec())
        }
    }

    fn windows_dir() -> String {
        std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())
    }

    /// The raw table of one address family; the buffer can grow between the size query and the read.
    fn table(family: u32) -> Option<Vec<u32>> {
        let (mut buf, mut size) = (Vec::<u32>::new(), 0u32);
        for _ in 0..5 {
            let at = (!buf.is_empty()).then(|| buf.as_mut_ptr().cast());
            match unsafe { GetExtendedTcpTable(at, &mut size, false, family, TCP_TABLE_OWNER_PID_LISTENER, 0) } {
                0 => return Some(buf),
                TOO_SMALL => {
                    buf = vec![0; (size as usize).div_ceil(4) + 64];
                    size = (buf.len() * 4) as u32;
                }
                _ => return None,
            }
        }
        None
    }

    /// (address, port, PID) of every listening socket. The port sits in the low 16 bits, in network order.
    fn sockets() -> Vec<(IpAddr, u16, u32)> {
        let mut out = Vec::new();
        if let Some(buf) = table(AF_INET.0 as u32) {
            let t = buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID;
            let room = (buf.len() * 4).saturating_sub(4) / size_of::<MIB_TCPROW_OWNER_PID>();
            let rows = unsafe { std::slice::from_raw_parts(std::ptr::addr_of!((*t).table).cast::<MIB_TCPROW_OWNER_PID>(), ((*t).dwNumEntries as usize).min(room)) };
            out.extend(rows.iter().map(|r| (IpAddr::V4(Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes())), u16::from_be(r.dwLocalPort as u16), r.dwOwningPid)));
        }
        if let Some(buf) = table(AF_INET6.0 as u32) {
            let t = buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID;
            let room = (buf.len() * 4).saturating_sub(4) / size_of::<MIB_TCP6ROW_OWNER_PID>();
            let rows = unsafe { std::slice::from_raw_parts(std::ptr::addr_of!((*t).table).cast::<MIB_TCP6ROW_OWNER_PID>(), ((*t).dwNumEntries as usize).min(room)) };
            out.extend(rows.iter().map(|r| (IpAddr::V6(Ipv6Addr::from(r.ucLocalAddr)), u16::from_be(r.dwLocalPort as u16), r.dwOwningPid)));
        }
        out
    }

    struct Details {
        name: String,
        path: Option<String>,
        mine: bool,
    }

    fn details(pid: u32) -> Details {
        if pid == 4 {
            return Details { name: "System".into(), path: None, mine: false };
        }
        let Ok(process) = Handle::open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return Details { name: String::new(), path: None, mine: false } };
        let path = process.image_path();
        let name = path.as_deref().and_then(|p| p.rsplit(['\\', '/']).next()).unwrap_or_default().to_string();
        Details { name, path, mine: process.is_mine() }
    }

    pub fn read() -> Result<Vec<Listener>, String> {
        let (own, dir) = (unsafe { GetCurrentProcessId() }, windows_dir());
        let mut known: HashMap<u32, Details> = HashMap::new();
        let all = sockets()
            .into_iter()
            .map(|(addr, port, pid)| {
                let d = known.entry(pid).or_insert_with(|| details(pid));
                Listener { port, addr: addr.to_string(), pid, name: d.name.clone(), path: d.path.clone(), can_end: may_end(pid, own, d.mine, d.path.as_deref(), &dir) }
            })
            .collect();
        Ok(finish(all))
    }

    pub fn end(pid: u32, port: u16) -> Result<End, String> {
        let own = unsafe { GetCurrentProcessId() };
        if system_pid(pid) || pid == own {
            return Ok(End::Denied);
        }
        let process = match Handle::open(pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION) {
            Ok(p) => p,
            Err(e) if e.code() == HRESULT::from_win32(NO_SUCH_PID) => return Ok(End::Gone),
            Err(_) => return Ok(End::Denied),
        };
        // From here the handle holds this PID: what is checked below is the process that gets ended.
        if !sockets().iter().any(|&(_, p, owner)| p == port && owner == pid) {
            return Ok(End::Gone);
        }
        if !may_end(pid, own, process.is_mine(), process.image_path().as_deref(), &windows_dir()) {
            return Ok(End::Denied);
        }
        // A server in a console has no window to ask politely (WM_CLOSE would go nowhere), so this is the only way.
        Ok(if unsafe { TerminateProcess(process.0, 1) }.is_ok() { End::Ended } else { End::Denied })
    }

    pub fn reachable_on_localhost(port: u16) -> bool {
        sockets().iter().any(|&(addr, p, _)| p == port && answers_on_localhost(addr))
    }
}

#[cfg(windows)]
use win as platform;

/// Blocking reads belong off the async workers.
async fn blocking<T: Send + 'static>(job: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(job).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ports_list() -> Result<Vec<Listener>, String> {
    blocking(platform::read).await
}

/// Ends the process listening on `port` with that PID, if it is still the same listener and may be ended.
#[tauri::command]
pub async fn ports_end(pid: u32, port: u16) -> Result<End, String> {
    blocking(move || platform::end(pid, port)).await
}

/// Opens http://localhost:PORT in the default browser. The address is built here and only for a port that listens on
/// loopback or on every address, so the page cannot open anything else.
#[tauri::command]
pub async fn ports_open(port: u16) -> Result<(), String> {
    blocking(move || {
        if port == 0 || !platform::reachable_on_localhost(port) {
            return Err("not-local".into());
        }
        crate::open_url(&format!("http://localhost:{port}"))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listener(port: u16, pid: u32, addr: &str) -> Listener {
        Listener { port, addr: addr.into(), pid, name: "node".into(), path: None, can_end: true }
    }

    #[test]
    fn protected_processes_are_never_endable() {
        let dir = r"C:\Windows";
        // The idle process, System, launchd and Ridge itself, even when everything else says yes.
        assert!(!may_end(0, 100, true, None, dir) && !may_end(4, 100, true, None, dir) && !may_end(1, 100, true, None, dir));
        assert!(!may_end(100, 100, true, None, dir));
        // Somebody else's, or unreadable (elevated).
        assert!(!may_end(200, 100, false, Some(r"C:\tools\node.exe"), dir));
        // A Windows component that runs as the user, whatever the case or slash.
        assert!(!may_end(200, 100, true, Some(r"C:\Windows\System32\svchost.exe"), dir));
        assert!(!may_end(200, 100, true, Some(r"c:\windows/system32/svchost.exe"), dir));
        // The user's own program, also one whose folder only starts like the Windows folder.
        assert!(may_end(200, 100, true, Some(r"C:\Users\me\node.exe"), dir));
        assert!(may_end(200, 100, true, Some(r"C:\Windows.old\tool.exe"), dir));
        // A path that cannot be read cannot be shown to be outside the Windows folder: not endable. Without a
        // folder to check against (empty), it is.
        assert!(!may_end(200, 100, true, None, dir));
        assert!(may_end(200, 100, true, None, ""));
    }

    #[test]
    fn only_loopback_and_wildcard_open_in_the_browser() {
        let ok = |a: &str| answers_on_localhost(a.parse().unwrap());
        assert!(ok("127.0.0.1") && ok("127.0.0.2") && ok("::1") && ok("0.0.0.0") && ok("::") && ok("::ffff:127.0.0.1"));
        assert!(!ok("192.168.1.20") && !ok("fe80::1") && !ok("10.0.0.5"));
    }

    #[test]
    fn listeners_sort_by_port_and_lose_duplicates() {
        let all = finish(vec![listener(8080, 5, "0.0.0.0"), listener(3000, 9, "::1"), listener(3000, 2, "127.0.0.1"), listener(8080, 5, "0.0.0.0")]);
        let order: Vec<_> = all.iter().map(|l| (l.port, l.pid)).collect();
        assert_eq!(order, [(3000, 2), (3000, 9), (8080, 5)]);
    }

    /// With the env var set this test is the child of `ends_a_listening_process`: it listens and waits to be ended.
    #[cfg(windows)]
    #[test]
    fn listen_as_child() {
        if std::env::var_os("RIDGE_PORTS_CHILD").is_none() {
            return;
        }
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        println!("PORT={}", socket.local_addr().unwrap().port());
        std::thread::sleep(std::time::Duration::from_secs(60));
    }

    #[cfg(windows)]
    #[test]
    fn sees_own_listener_but_will_not_end_it() {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        let found = platform::read().unwrap().into_iter().find(|l| l.port == port).expect("own listener in the table");
        assert_eq!((found.addr.as_str(), found.pid), ("127.0.0.1", std::process::id()));
        assert!(found.name.to_lowercase().ends_with(".exe") && found.path.is_some());
        assert!(!found.can_end, "Ridge never offers to end itself");
        assert_eq!(platform::end(std::process::id(), port).unwrap(), End::Denied);
        assert!(platform::reachable_on_localhost(port));
    }

    #[cfg(windows)]
    #[test]
    fn ends_a_listening_process() {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["listen_as_child", "--nocapture", "--test-threads=1"])
            .env("RIDGE_PORTS_CHILD", "1")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        // libtest has printed "test ... " on the same line by then, so the marker is not at the start.
        let port: u16 = lines.map_while(Result::ok).find_map(|l| l.split_once("PORT=").and_then(|(_, p)| p.trim().parse().ok())).unwrap_or_else(|| {
            let _ = child.kill();
            panic!("the child reports its port")
        });
        let pid = child.id();

        let found = platform::read().unwrap().into_iter().find(|l| l.port == port && l.pid == pid).expect("the child's listener");
        assert!(found.can_end, "{found:?}");
        assert_eq!(platform::end(pid, port).unwrap(), End::Ended);
        child.wait().unwrap();
        // Same listener again: it is gone.
        assert_eq!(platform::end(pid, port).unwrap(), End::Gone);
    }
}
