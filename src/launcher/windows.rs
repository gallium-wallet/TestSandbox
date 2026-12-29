//! Windows: starts the three programs, each in an AppContainer of its own,
//! connects them with pipes, and then only waits for one of them to end.
//! No window; it reads nothing from the programs it starts.
//!
//! An AppContainer has nothing it was not given. The app is given the
//! internet, the signer the wallets folder, Bluetooth nothing.
//! For this test only, it also listens on 127.0.0.1 (as Tor would).

use std::ffi::{OsStr, c_void};
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::Isolation::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
};
use windows_sys::Win32::System::Console::{STD_ERROR_HANDLE, SetStdHandle};
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow};

/// More replacements than this within a minute: something is wrong.
const MAX_RESTARTS: usize = 5;
/// Ended sooner than this: perhaps OpenGL, so next time without it.
const EARLY: Duration = Duration::from_secs(12);
/// PROCESS_CREATION_CHILD_PROCESS_RESTRICTED
const NO_CHILDREN: u32 = 1;
/// SE_GROUP_ENABLED, for a capability.
const ENABLED: u32 = 4;

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn ok(what: &str, yes: i32) -> io::Result<()> {
    if yes != 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    Err(io::Error::new(e.kind(), format!("{what}: {e}")))
}

fn ok_code(what: &str, code: u32) -> io::Result<()> {
    if code == 0 {
        return Ok(());
    }
    Err(io::Error::other(format!("{what}: {}", io::Error::from_raw_os_error(code as i32))))
}

/// (read end, write end), not inherited unless named for a program.
fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut r, mut w) = (null_mut(), null_mut());
    // SAFETY: valid out-pointers; both handles are new and ours.
    unsafe {
        ok("CreatePipe", CreatePipe(&mut r, &mut w, null(), 0))?;
        Ok((OwnedHandle::from_raw_handle(r), OwnedHandle::from_raw_handle(w)))
    }
}

/// An AppContainer: a name and the identity Windows makes of it. The
/// identity is kept for as long as the launcher runs.
struct Container {
    name: Vec<u16>,
    sid: PSID,
}

impl Container {
    fn new(name: &str) -> io::Result<Container> {
        let name = wide(name);
        let mut sid = null_mut();
        if cfg!(feature = "wine") {
            return Ok(Container { name, sid });
        }
        // SAFETY: NUL-terminated names and a valid out-pointer.
        let mut hr = unsafe {
            CreateAppContainerProfile(name.as_ptr(), name.as_ptr(), name.as_ptr(), null(), 0, &mut sid)
        };
        if hr as u32 == 0x8007_00B7 {
            // Left from a run that did not end properly.
            // SAFETY: as above.
            hr = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid) };
        }
        if hr < 0 {
            return Err(io::Error::other(format!("AppContainer: error {:#x}", hr as u32)));
        }
        Ok(Container { name, sid })
    }

    /// Adds this container to those who may use `folder` and what is in it.
    fn allow(&self, folder: &Path, access: u32) -> io::Result<()> {
        if cfg!(feature = "wine") {
            return Ok(());
        }
        let path = wide(folder);
        let (mut old, mut new, mut descriptor) = (null_mut(), null_mut(), null_mut());
        // SAFETY: valid pointers throughout; `old` points into `descriptor`,
        // freed last; `new` is freed after its use.
        unsafe {
            ok_code("GetNamedSecurityInfo", GetNamedSecurityInfoW(
                path.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION,
                null_mut(), null_mut(), &mut old, null_mut(), &mut descriptor,
            ))?;
            let mut entry: EXPLICIT_ACCESS_W = std::mem::zeroed();
            entry.grfAccessPermissions = access;
            entry.grfAccessMode = GRANT_ACCESS;
            entry.grfInheritance = SUB_CONTAINERS_AND_OBJECTS_INHERIT;
            entry.Trustee.TrusteeForm = TRUSTEE_IS_SID;
            entry.Trustee.TrusteeType = TRUSTEE_IS_UNKNOWN;
            entry.Trustee.ptstrName = self.sid.cast();
            let mut r = ok_code("SetEntriesInAcl", SetEntriesInAclW(1, &entry, old, &mut new));
            if r.is_ok() {
                r = ok_code("SetNamedSecurityInfo", SetNamedSecurityInfoW(
                    path.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION,
                    null_mut(), null_mut(), new, null(),
                ));
                LocalFree(new.cast());
            }
            LocalFree(descriptor);
            r
        }
    }

    /// Removes the profile Windows keeps for it.
    fn forget(&self) {
        if cfg!(feature = "wine") {
            return;
        }
        // SAFETY: a NUL-terminated name.
        unsafe { DeleteAppContainerProfile(self.name.as_ptr()) };
    }
}

struct Program {
    name: &'static str,
    tag: u8,
    exe: PathBuf,
    container: Container,
    internet: bool,
    software: bool,
    process: Option<OwnedHandle>,
    pid: u32,
    starts: Vec<Instant>,
}

impl Program {
    /// Starts it in its container, unable to start programs itself, with
    /// these handles and no others.
    fn spawn(&mut self, job: &OwnedHandle, stdin: &OwnedHandle, stdout: &OwnedHandle, log: &File) -> io::Result<()> {
        let drawing = if self.software { "winit-software" } else { "winit-femtovg" };
        // SAFETY: always sound on Windows.
        unsafe { std::env::set_var("SLINT_BACKEND", drawing) };
        let exe = wide(&self.exe);
        let folder = wide(self.exe.parent().unwrap_or(Path::new(".")));
        let mut handles: Vec<HANDLE> = vec![stdin.as_raw_handle(), stdout.as_raw_handle(), log.as_raw_handle()];
        let inherit = |yes: u32| {
            for h in [stdin.as_raw_handle(), stdout.as_raw_handle(), log.as_raw_handle()] {
                // SAFETY: open handles of ours.
                unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, yes) };
            }
        };
        // The capability "internetClient", freed with the launcher.
        let mut internet: PSID = null_mut();
        // SAFETY: all buffers outlive CreateProcessW and the attribute list
        // that points to them; sizes are those of what is passed; the new
        // process's handles are ours to close.
        unsafe {
            ok("internetClient", ConvertStringSidToSidW(wide("S-1-15-3-1").as_ptr(), &mut internet))?;
            let mut capability = SID_AND_ATTRIBUTES { Sid: internet, Attributes: ENABLED };
            let mut security = SECURITY_CAPABILITIES {
                AppContainerSid: self.container.sid,
                Capabilities: if self.internet { &mut capability } else { null_mut() },
                CapabilityCount: self.internet.into(),
                Reserved: 0,
            };
            let mut children = NO_CHILDREN;

            let mut size = 0;
            InitializeProcThreadAttributeList(null_mut(), 3, 0, &mut size);
            let mut buffer = vec![0u64; size / 8 + 1];
            let list: LPPROC_THREAD_ATTRIBUTE_LIST = buffer.as_mut_ptr().cast();
            ok("attribute list", InitializeProcThreadAttributeList(list, 3, 0, &mut size))?;
            let set = |which: u32, value: *mut c_void, size: usize| {
                ok("attribute", UpdateProcThreadAttribute(list, 0, which as usize, value, size, null_mut(), null()))
            };
            let mut new: PROCESS_INFORMATION = std::mem::zeroed();
            let r = (|| {
                if !cfg!(feature = "wine") {
                    set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, (&raw mut security).cast(), size_of_val(&security))?;
                }
                set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles.as_mut_ptr().cast(), size_of_val(&handles[..]))?;
                set(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, (&raw mut children).cast(), 4)?;
                let mut start: STARTUPINFOEXW = std::mem::zeroed();
                start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
                start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
                start.StartupInfo.hStdInput = stdin.as_raw_handle();
                start.StartupInfo.hStdOutput = stdout.as_raw_handle();
                start.StartupInfo.hStdError = log.as_raw_handle();
                start.lpAttributeList = list;
                inherit(HANDLE_FLAG_INHERIT);
                let r = ok("CreateProcess", CreateProcessW(
                    exe.as_ptr(), null_mut(), null(), null(), 1,
                    EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED,
                    null(), folder.as_ptr(), &start.StartupInfo, &mut new,
                ));
                inherit(0);
                r
            })();
            DeleteProcThreadAttributeList(list);
            r?;
            let (process, thread) = (OwnedHandle::from_raw_handle(new.hProcess), OwnedHandle::from_raw_handle(new.hThread));
            // In the job before its first instruction: it ends with us.
            if let Err(e) = ok("job", AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle())) {
                TerminateProcess(process.as_raw_handle(), 1);
                return Err(e);
            }
            ResumeThread(thread.as_raw_handle());
            self.process = Some(process);
        }
        self.pid = unsafe { GetProcessId(self.handle()) };
        self.starts.push(Instant::now());
        eprintln!("launcher: {} started (pid {}, {drawing})", self.name, self.pid);
        Ok(())
    }

    fn handle(&self) -> HANDLE {
        self.process.as_ref().map_or(null_mut(), |p| p.as_raw_handle())
    }

    /// Two new pipes, one end of each to the program and one to the app.
    /// Our own copies close when this returns: the launcher cannot listen.
    fn connect(&mut self, job: &OwnedHandle, app: HANDLE, to_app: &mut File, log: &File) -> io::Result<()> {
        let (to_read, to_write) = pipe()?;
        let (from_read, from_write) = pipe()?;
        self.spawn(job, &to_read, &from_write, log)?;
        let mut message = vec![self.tag];
        for end in [&from_read, &to_write] {
            let mut there: HANDLE = null_mut();
            // SAFETY: open handles; `there` is a number in the app's process.
            ok("DuplicateHandle", unsafe {
                DuplicateHandle(GetCurrentProcess(), end.as_raw_handle(), app, &mut there, 0, 0, DUPLICATE_SAME_ACCESS)
            })?;
            message.extend_from_slice(&(there as usize as u64).to_le_bytes());
        }
        to_app.write_all(&message)
    }

    /// Notes that it ended; whether that was right after its start.
    fn ended(&mut self) -> bool {
        let mut code = 0;
        // SAFETY: a process handle of ours and a valid out-pointer.
        unsafe { GetExitCodeProcess(self.handle(), &mut code) };
        self.process = None;
        eprintln!("launcher: {} ended (code {code:#x})", self.name);
        code != 0 && self.starts.last().is_some_and(|t| t.elapsed() < EARLY)
    }

    fn may_restart(&mut self) -> bool {
        self.starts.retain(|t| t.elapsed() < Duration::from_secs(60));
        self.starts.len() <= MAX_RESTARTS
    }
}

/// What is in it ends when the launcher does, however that ends.
fn job() -> io::Result<OwnedHandle> {
    // SAFETY: a new job of ours, and a structure with its size.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        ok("CreateJobObject", (!job.is_null()).into())?;
        let job = OwnedHandle::from_raw_handle(job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        ok("SetInformationJobObject", SetInformationJobObject(
            job.as_raw_handle(), JobObjectExtendedLimitInformation,
            (&raw const limits).cast(), size_of_val(&limits) as u32,
        ))?;
        Ok(job)
    }
}

/// For comparison: what an ordinary program can do to the signer.
fn ordinary(signer: u32) {
    // SAFETY: asks for a handle and closes it.
    let can = unsafe {
        let h = OpenProcess(PROCESS_VM_READ, 0, signer);
        !h.is_null() && CloseHandle(h) != 0
    };
    eprintln!(
        "launcher: a program without a sandbox {} open the signer's memory",
        if can { "CAN" } else { "cannot" }
    );
}

/// One run of all three. True: the app ended right after its start.
fn session(app: &mut Program, helpers: &mut [Program; 2], log: &File) -> io::Result<bool> {
    let job = job()?;
    let (app_end, to_app) = pipe()?;
    let mut to_app = File::from(to_app);
    app.spawn(&job, &app_end, &OwnedHandle::from(log.try_clone()?), log)?;
    drop(app_end);
    for h in helpers.iter_mut() {
        if let Err(e) = h.connect(&job, app.handle(), &mut to_app, log) {
            eprintln!("launcher: {}: {e}", h.name);
        }
    }
    ordinary(helpers[0].pid);

    loop {
        let mut handles = vec![app.handle()];
        handles.extend(helpers.iter().map(Program::handle).filter(|h| !h.is_null()));
        // SAFETY: open process handles of ours.
        let n = unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE) };
        let Some(&which) = handles.get(n as usize) else {
            return Err(io::Error::last_os_error());
        };
        if which == app.handle() {
            break;
        }
        let Some(h) = helpers.iter_mut().find(|h| h.handle() == which) else { continue };
        if h.ended() {
            h.software = true;
        }
        if !h.may_restart() {
            eprintln!("launcher: {} ended too often, not started again", h.name);
        } else if let Err(e) = h.connect(&job, app.handle(), &mut to_app, log) {
            eprintln!("launcher: {}: {e}", h.name);
        }
    }
    let early = app.ended();
    // The app's pipes closed with it: the others end by themselves, or with
    // the job when this returns.
    for h in helpers.iter_mut().filter(|h| h.process.is_some()) {
        // SAFETY: a process handle of ours.
        unsafe { WaitForSingleObject(h.handle(), 2000) };
        h.ended();
    }
    Ok(early)
}

fn run(folder: &Path, log: &File) -> io::Result<()> {
    let (programs, wallets) = (folder.join("programs"), folder.join("wallets"));
    // Something to protect: a pretend wallet file.
    std::fs::create_dir_all(&wallets)?;
    std::fs::write(wallets.join("pretend-wallet.txt"), "Not a real wallet: only the signer may read this.\n")?;

    // Where Tor would listen.
    let local = std::net::TcpListener::bind("127.0.0.1:0")?;
    // SAFETY: always sound on Windows.
    unsafe {
        std::env::set_var("TESTSANDBOX_PORT", local.local_addr()?.port().to_string());
        std::env::set_var("TESTSANDBOX_LAUNCHER", std::process::id().to_string());
        std::env::set_var("TESTSANDBOX_HOME", std::env::home_dir().unwrap_or_default());
    }
    std::thread::spawn(move || local.incoming().for_each(drop));

    let program = |name, tag, exe: &str, internet| -> io::Result<Program> {
        let container = Container::new(&format!("TestSandbox.{name}"))?;
        container.allow(&programs, FILE_GENERIC_READ | FILE_GENERIC_EXECUTE)?;
        Ok(Program {
            name, tag, exe: programs.join(exe), container, internet,
            software: false, process: None, pid: 0, starts: Vec::new(),
        })
    };
    let mut app = program("app", b'A', "app.exe", true)?;
    let mut helpers = [
        program("signer", b'S', "signer.exe", false)?,
        program("bluetooth", b'B', "bluetooth.exe", false)?,
    ];
    helpers[0].container.allow(&wallets, FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE)?;

    let mut r = session(&mut app, &mut helpers, log);
    if matches!(r, Ok(true)) {
        eprintln!("launcher: once more, everything without OpenGL");
        app.software = true;
        helpers.iter_mut().for_each(|h| h.software = true);
        r = session(&mut app, &mut helpers, log);
    }
    for p in [&app, &helpers[0], &helpers[1]] {
        p.container.forget();
    }
    r.map(|_| ())
}

pub fn main() {
    // Opened again: bring the app forward instead.
    let name = wide("Local\\TestSandbox.launcher");
    // SAFETY: NUL-terminated names; the mutex is kept until we end.
    unsafe {
        CreateMutexW(null(), 0, name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let window = FindWindowW(null(), wide("Test App").as_ptr());
            if !window.is_null() {
                ShowWindow(window, SW_RESTORE);
                SetForegroundWindow(window);
            }
            return;
        }
    }
    let Some(folder) = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())) else { return };
    let Ok(log) = File::create(folder.join("log.txt")) else { return };
    // SAFETY: `log` lives until the end of main.
    unsafe { SetStdHandle(STD_ERROR_HANDLE, log.as_raw_handle()) };
    match run(&folder, &log) {
        Ok(()) => eprintln!("launcher: done"),
        Err(e) => eprintln!("launcher: {e}"),
    }
}
