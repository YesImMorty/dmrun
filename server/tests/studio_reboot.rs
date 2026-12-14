//! Real Studio child on loopback. In particular Windows must not leave the
//! second generation serving without a parent handle and control pipe.
use dmrun_studio::operator::{store::CreateInstanceRequest, OperatorManager};
use std::net::TcpListener;
use std::sync::{atomic::AtomicBool, Arc};
use std::time::{Duration, Instant};

struct Shutdown(Arc<OperatorManager>);

impl Drop for Shutdown {
    fn drop(&mut self) {
        self.0.shutdown_and_join();
    }
}

fn fixture(root: &std::path::Path, program: &str) -> Shutdown {
    let world = root.join("game");
    std::fs::create_dir(&world).unwrap();
    std::fs::write(world.join("round.dme"), program).unwrap();
    let port = TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let op = OperatorManager::new(
        root.join("studio"),
        Some(env!("CARGO_BIN_EXE_dmrun").into()),
        Arc::new(AtomicBool::new(false)),
        false,
    )
    .unwrap();
    op.store
        .create(CreateInstanceRequest {
            id: Some("game".into()),
            name: "Round".into(),
            worktree_dir: Some(world.to_str().unwrap().to_owned()),
            dme_path: Some("round.dme".into()),
            bind_addr: Some("127.0.0.1".into()),
            http_port: Some(port),
            extra_args: Some(vec!["--no-hub".into()]),
            no_cache: Some(true),
            auto_restart: Some(false),
            ..Default::default()
        })
        .unwrap();

    Shutdown(op)
}

#[test]
fn managed_round_reboot_keeps_supervision_without_crash_restart() {
    let root = tempfile::tempdir().unwrap();
    let world = root.path().join("game");
    let instance = fixture(
        root.path(),
        r#"/world
    fps = 20
/world/New()
    if(fexists("next"))
        text2file("started", "second")
        return
    spawn(1)
        while(!fexists("next"))
            sleep(1)
        world.Reboot()
"#,
    );
    let op = &instance.0;
    let wait = |previous| {
        let started = Instant::now();
        loop {
            op.supervisor.poll_telemetry_tick();
            let state = op.get_view("game").unwrap().runtime;
            if let Some(t) = state
                .telemetry
                .filter(|t| t.readiness_verified && t.epoch != previous)
            {
                assert_eq!(state.crash_count, 0);
                assert!(op.supervisor.is_running("game"));
                return (state.pid.unwrap(), t.epoch.unwrap());
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "no managed ready successor"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let initial = op.supervisor.start("game").unwrap();
    let (pid, epoch) = wait(None);
    assert_eq!(pid, initial);
    std::fs::write(world.join("next"), "go").unwrap();
    let (next, _) = wait(Some(epoch));
    assert!(world.join("second").exists());
    if cfg!(unix) {
        assert_eq!(next, initial);
    }
    assert!(op.supervisor.stop("game").unwrap());
    assert!(!op.supervisor.is_running("game"));
}

#[cfg(windows)]
#[test]
fn held_reboot_cannot_launch_an_untracked_replacement() {
    let root = tempfile::tempdir().unwrap();
    let instance = fixture(
        root.path(),
        r#"/world/New()
    if(!fexists("once"))
        text2file("started", "once")
        spawn(1)
            world.Reboot()
"#,
    );
    let op = &instance.0;
    assert!(op.deploy_instance("game", Some("immediate")).is_err());
    assert!(root.path().join("game/once").exists());
    assert!(!op.supervisor.is_running("game"));
    let state = op.get_view("game").unwrap().runtime;
    assert!(state.deployment.retry_held);
    assert_eq!(state.deployment.blocked.as_deref(), Some("startup_failed"));
}
