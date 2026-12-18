//! Windows service ("RemoteDesk"): starts at boot as LocalSystem and keeps a helper process
//! running in the active console session. The helper runs as SYSTEM too, so it can capture and
//! control the lock screen, login screen and UAC prompts (the secure "Winlogon" desktop).
//!
//! The helper is placed in a kill-on-close job object: if the service dies, so does the helper,
//! so there is never more than one agent registered with the signaling server.

use crate::config::{self, Config};
use anyhow::{Context, Result, anyhow};
use log::{error, info, warn};
use std::ffi::{OsString, c_void};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT};
use windows::Win32::Security::{
    DuplicateTokenEx, SecurityIdentification, SetTokenInformation, TOKEN_ALL_ACCESS, TokenPrimary,
    TokenSessionId,
};
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW,
    GetCurrentProcess, OpenProcessToken, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW,
    TerminateProcess, WaitForSingleObject,
};
use windows::core::PWSTR;
use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept,
    ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
    ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};

pub const SERVICE_NAME: &str = "RemoteDesk";

define_windows_service!(ffi_service_main, service_main);

pub fn dispatch() -> Result<()> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main).context("not started by the service manager")?;
    Ok(())
}

fn service_main(_args: Vec<OsString>) {
    if let Err(e) = run_service() {
        error!("service failed: {e:#}");
    }
}

struct Helper {
    session: u32,
    process: HANDLE,
    started: Instant,
}

impl Helper {
    fn alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.process, 0) == WAIT_TIMEOUT }
    }
    fn kill(self) {
        unsafe {
            let _ = TerminateProcess(self.process, 0);
            let _ = CloseHandle(self.process);
        }
    }
}

fn run_service() -> Result<()> {
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let status = service_control_handler::register(SERVICE_NAME, move |ctrl| match ctrl {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = stop_tx.send(());
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    })?;
    let set = |state: ServiceState, accept: ServiceControlAccept| {
        let _ = status.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: accept,
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint: Duration::from_secs(5),
            process_id: None,
        });
    };
    set(ServiceState::Running, ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN);
    info!("service started");

    let job = unsafe { create_kill_job()? };
    let mut helper: Option<Helper> = None;
    let mut backoff = Duration::from_secs(1);
    let mut next_spawn = Instant::now();

    loop {
        if stop_rx.recv_timeout(Duration::from_millis(1000)).is_ok() {
            break;
        }
        let session = unsafe { WTSGetActiveConsoleSessionId() };
        if session == u32::MAX {
            continue; // no console session (transitioning)
        }
        if let Some(h) = &helper {
            let session_changed = h.session != session;
            if session_changed || !h.alive() {
                let h = helper.take().unwrap();
                info!("helper in session {} ended/replaced (console session now {session})", h.session);
                if session_changed {
                    // Logon/logoff/user switch: follow immediately.
                    next_spawn = Instant::now();
                } else {
                    // Crash: back off if it keeps dying quickly.
                    backoff = if h.started.elapsed() < Duration::from_secs(15) {
                        (backoff * 2).min(Duration::from_secs(60))
                    } else {
                        Duration::from_secs(1)
                    };
                    next_spawn = Instant::now() + backoff;
                }
                h.kill();
            }
        }
        if helper.is_none() && Instant::now() >= next_spawn {
            match unsafe { spawn_helper(session, job) } {
                Ok(p) => {
                    info!("helper started in session {session}");
                    helper = Some(Helper { session, process: p, started: Instant::now() });
                }
                Err(e) => {
                    warn!("failed to start helper in session {session}: {e:#}");
                    next_spawn = Instant::now() + backoff;
                    backoff = (backoff * 2).min(Duration::from_secs(60));
                }
            }
        }
    }

    if let Some(h) = helper.take() {
        h.kill();
    }
    unsafe {
        let _ = CloseHandle(job);
    }
    info!("service stopped");
    set(ServiceState::Stopped, ServiceControlAccept::empty());
    Ok(())
}

unsafe fn create_kill_job() -> Result<HANDLE> {
    unsafe {
        let job = CreateJobObjectW(None, None)?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )?;
        Ok(job)
    }
}

/// Launch `<this exe> helper` as SYSTEM inside `session`.
unsafe fn spawn_helper(session: u32, job: HANDLE) -> Result<HANDLE> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut token)?;
        let mut dup = HANDLE::default();
        let r = DuplicateTokenEx(token, TOKEN_ALL_ACCESS, None, SecurityIdentification, TokenPrimary, &mut dup);
        let _ = CloseHandle(token);
        r?;
        let cleanup = |dup: HANDLE| {
            let _ = CloseHandle(dup);
        };
        if let Err(e) = SetTokenInformation(dup, TokenSessionId, &session as *const u32 as *const c_void, 4) {
            cleanup(dup);
            return Err(e.into());
        }
        let mut env: *mut c_void = std::ptr::null_mut();
        let _ = CreateEnvironmentBlock(&mut env, Some(dup), false);

        let exe = std::env::current_exe()?;
        let mut cmd: Vec<u16> = format!("\"{}\" helper", exe.display()).encode_utf16().chain([0]).collect();
        let mut desktop: Vec<u16> = "winsta0\\default".encode_utf16().chain([0]).collect();
        let si = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop.as_mut_ptr()),
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        let r = CreateProcessAsUserW(
            Some(dup),
            None,
            Some(PWSTR(cmd.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
            if env.is_null() { None } else { Some(env) },
            None,
            &si,
            &mut pi,
        );
        if !env.is_null() {
            let _ = DestroyEnvironmentBlock(env);
        }
        cleanup(dup);
        r?;
        if let Err(e) = AssignProcessToJobObject(job, pi.hProcess) {
            warn!("could not add helper to job: {e}");
        }
        ResumeThread(pi.hThread);
        let _ = CloseHandle(pi.hThread);
        Ok(pi.hProcess)
    }
}

// ---------------------------------------------------------------- install / uninstall

pub fn install_dir() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join("RemoteDesk")
}

fn admin_hint<T>(r: windows_service::Result<T>) -> Result<T> {
    r.map_err(|e| anyhow!("{e} (run this from an Administrator terminal)"))
}

fn run(cmd: &str, args: &[&str]) -> Result<()> {
    let st = std::process::Command::new(cmd).args(args).output()?;
    if !st.status.success() {
        return Err(anyhow!("{cmd} {:?} failed: {}", args, String::from_utf8_lossy(&st.stderr)));
    }
    Ok(())
}

fn stop_and_wait(svc: &windows_service::service::Service) {
    if let Ok(s) = svc.query_status() {
        if s.current_state != ServiceState::Stopped {
            let _ = svc.stop();
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(250));
                if svc.query_status().map(|s| s.current_state == ServiceState::Stopped).unwrap_or(true) {
                    break;
                }
            }
        }
    }
}

pub fn install() -> Result<()> {
    let mgr = admin_hint(ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    ))?;

    // Stop an existing install so the binary can be replaced.
    let existing = mgr
        .open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS | ServiceAccess::STOP)
        .ok();
    if let Some(svc) = &existing {
        println!("Stopping existing service…");
        stop_and_wait(svc);
    }

    // 1. Binary -> Program Files
    let dir = install_dir();
    std::fs::create_dir_all(&dir)?;
    let target = dir.join("remotedesk-agent.exe");
    let me = std::env::current_exe()?;
    if me.canonicalize()? != target.canonicalize().unwrap_or_default() {
        std::fs::copy(&me, &target).with_context(|| format!("copying to {}", target.display()))?;
    }
    println!("Installed binary  : {}", target.display());

    // 2. Config -> ProgramData (migrate the portable config if this is the first install)
    let pd = config::program_data_dir();
    std::fs::create_dir_all(pd.join("logs"))?;
    let pd_cfg = pd.join("agent.json");
    if !pd_cfg.exists() {
        let user_cfg = config::user_dir().join("agent.json");
        let cfg = Config::load_from_or_create(user_cfg)?;
        cfg.save_to(&pd_cfg)?;
        println!("Migrated config   : {}", pd_cfg.display());
    }
    Config::load_from_or_create(pd_cfg.clone())?.write_public_info();
    // Lock the directory down: only SYSTEM and Administrators (it holds the password key).
    run("icacls", &[pd.to_str().unwrap(), "/inheritance:r", "/grant:r", "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F"])?;
    println!("Config (protected): {}", pd_cfg.display());

    // 3. Allow services to generate Ctrl+Alt+Del (SoftwareSASGeneration = 1: services)
    run("reg", &[
        "add", r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System",
        "/v", "SoftwareSASGeneration", "/t", "REG_DWORD", "/d", "1", "/f",
    ])?;

    // 4. Service
    let info = ServiceInfo {
        name: SERVICE_NAME.into(),
        display_name: "RemoteDesk Agent".into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: target.clone(),
        launch_arguments: vec!["service".into()],
        dependencies: vec![],
        account_name: None, // LocalSystem
        account_password: None,
    };
    drop(existing);
    let access = ServiceAccess::QUERY_STATUS | ServiceAccess::START | ServiceAccess::STOP | ServiceAccess::CHANGE_CONFIG;
    let svc = match mgr.open_service(SERVICE_NAME, access) {
        Ok(s) => {
            s.change_config(&info)?;
            s
        }
        Err(_) => admin_hint(mgr.create_service(&info, access))?,
    };
    let _ = svc.set_description("Remote access to this PC (RemoteDesk). Keeps a connection to your RemoteDesk server.");
    svc.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(3600)),
        reboot_msg: None,
        command: None,
        actions: Some(vec![
            ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(5) },
            ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(10) },
            ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(30) },
        ]),
    })?;
    let _ = svc.set_failure_actions_on_non_crash_failures(true);
    svc.start(&[] as &[&str])?;
    println!("Service 'RemoteDesk' installed and started (starts automatically with Windows).");
    Ok(())
}

pub fn uninstall() -> Result<()> {
    let mgr = admin_hint(ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT))?;
    let svc = admin_hint(mgr.open_service(
        SERVICE_NAME,
        ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE,
    ))?;
    stop_and_wait(&svc);
    svc.delete()?;
    println!("Service removed. Config kept at {} (delete it manually if you want).", config::program_data_dir().display());
    Ok(())
}

/// Restart the service if installed, so config changes take effect. Best effort.
pub fn restart_if_installed() {
    let Ok(mgr) = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT) else { return };
    let Ok(svc) = mgr.open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::START) else {
        return;
    };
    stop_and_wait(&svc);
    if svc.start(&[] as &[&str]).is_ok() {
        println!("Service restarted.");
    }
}
