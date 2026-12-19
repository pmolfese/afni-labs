//! Full executable coverage for the explicit AFNI plugout frontend.

use std::net::TcpListener;
use std::process::Command;
use std::thread;
use std::time::Duration;

use afni_io::plugout::{Acknowledgement, Limits, Server};

fn limits() -> Limits {
    Limits {
        connect_timeout: Duration::from_secs(4),
        io_timeout: Duration::from_secs(4),
        ..Limits::default()
    }
}

fn unused_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.local_addr().unwrap().port()
}

#[test]
fn executable_routes_afni_commands_through_plugout() {
    let server = Server::bind(("127.0.0.1", 0), limits()).unwrap();
    let control_port = server.local_addr().unwrap().port();
    let data_port = unused_port();
    let receiver = thread::spawn(move || {
        let mut session = server.accept().unwrap();
        assert_eq!(session.registration().name, "process-test");
        for expected in ["REDRAW", "FUTURE_PLUGIN payload='kept exactly'"] {
            let message = session.receive().unwrap().unwrap();
            assert_eq!(message.drive_afni(), Some(expected));
            session.acknowledge(Acknowledgement::Ok).unwrap();
        }
    });

    let output = Command::new(env!("CARGO_BIN_EXE_afni-drive"))
        .args([
            "afni",
            "--control-port",
            &control_port.to_string(),
            "--data-port",
            &data_port.to_string(),
            "--name",
            "process-test",
            "-com",
            "DRIVE_AFNI REDRAW",
            "-com",
            "FUTURE_PLUGIN payload='kept exactly'",
        ])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    receiver.join().unwrap();
}

#[test]
fn dry_run_prints_normalized_wire_commands_without_connecting() {
    let output = Command::new(env!("CARGO_BIN_EXE_afni-drive"))
        .args([
            "afni",
            "--dry-run",
            "-com",
            "DRIVE_AFNI REDRAW",
            "-com",
            "DATASET#N epi::red",
        ])
        .output()
        .unwrap();

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "DRIVE_AFNI REDRAW\nDRIVE_AFNI DATASET#N epi::red\n"
    );
    assert!(output.stderr.is_empty());
}
