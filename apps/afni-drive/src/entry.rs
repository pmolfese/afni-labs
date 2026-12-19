//! Shared executable entry point for `afni-drive` and its compatibility aliases.

use std::fs;
use std::io::{self, Write};
use std::process::ExitCode;
use std::thread;

use afni_io::drivesuma::command::Step;
use afni_io::drivesuma::{self, Session};
use afni_io::plugout::{Acknowledgement, Client, ClientConfig, DRIVE_AFNI_PREFIX};

use crate::cli::{Echo, Frontend, Invocation};
use crate::{Result, cli, prompt};

/// Run one installed frontend and translate its result into a process exit code.
pub fn main_entry(frontend: Frontend) -> ExitCode {
    match run(frontend) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}: {error}", frontend.program_name());
            ExitCode::FAILURE
        }
    }
}

fn run(frontend: Frontend) -> Result<()> {
    match cli::parse_env(frontend)? {
        Invocation::Help => print!("{}", frontend.help()),
        Invocation::Version => {
            println!("{} {}", frontend.program_name(), env!("CARGO_PKG_VERSION"))
        }
        Invocation::Prompt(args) => {
            let accepted = prompt::run(&prompt::parse(&args)?)?;
            println!("{}", if accepted { 1 } else { 0 });
        }
        Invocation::Drive(options) => drive_suma(options)?,
        Invocation::DriveAfni(options) => drive_afni(options)?,
    }
    Ok(())
}

fn drive_afni(options: cli::AfniOptions) -> Result<()> {
    if options.dry_run {
        for command in &options.commands {
            println!("{DRIVE_AFNI_PREFIX}{}", command.wire_command());
        }
        return Ok(());
    }

    let mut config = ClientConfig::new(&options.host, options.control_port, options.data_port);
    config.name = options.name;
    config.limits = options.limits;
    let mut client = Client::connect(&config)?;
    for (offset, command) in options.commands.iter().enumerate() {
        let wire_command = command.wire_command();
        if wire_command == "QUIT" {
            client.send_message_without_ack(&format!("{DRIVE_AFNI_PREFIX}{wire_command}"))?;
            break;
        }
        if client.send_drive_afni(wire_command)? == Acknowledgement::Bad {
            return Err(crate::Error::AfniCommandRejected {
                index: offset + 1,
                command: wire_command.to_owned(),
            });
        }
    }
    Ok(())
}

fn drive_suma(options: cli::Options) -> Result<()> {
    let mut session = if options.dry_run {
        None
    } else {
        Some(Session::open(
            &options.host,
            options.port,
            options.connect_timeout,
            options.close_timeout,
        )?)
    };
    let stream_name = session
        .as_ref()
        .map(|session| session.stream_name().to_string())
        .unwrap_or_else(|| format!("tcp:{}:{}", options.host, options.port));
    let mut transcript = drivesuma::start(&stream_name);
    if let Some(session) = session.as_mut() {
        session.write(&transcript)?;
    }

    let mut tracking_id = 2;
    let mut killed = false;
    let mut outplug = None;
    for step in &options.steps {
        match step {
            Step::Sleep(duration) => thread::sleep(duration.0),
            Step::Pause(message) => {
                let accepted = prompt::run(&prompt::PromptOptions {
                    title: "suma-drive".into(),
                    message: message.clone(),
                    terminal: true,
                })?;
                if !accepted {
                    break;
                }
            }
            Step::SetOutplug(path) => outplug = Some(path.clone()),
            Step::Surface(command) => {
                let (payload, tracking_count) = drivesuma::encode_surface(command, tracking_id)?;
                if let Some(session) = session.as_mut() {
                    session.write(&payload)?;
                }
                transcript.extend(payload);
                tracking_id += tracking_count;
            }
            Step::Remote(command) => {
                let payload = drivesuma::encode_command(command, tracking_id, &options.working_dir);
                if let Some(session) = session.as_mut() {
                    session.write(&payload)?;
                }
                transcript.extend(payload);
                tracking_id += 1;
                if command.name == "kill_suma" {
                    killed = true;
                    break;
                }
            }
        }
    }

    let tail = drivesuma::finish(&stream_name, killed);
    if let Some(session) = session.as_mut() {
        session.write(&tail)?;
    }
    transcript.extend(tail);
    emit_echo(&options.echo, &transcript)?;
    if let Some(session) = session {
        let (_, response) = session.close()?;
        if !response.is_empty() {
            if let Some(path) = outplug {
                fs::write(path, response)?;
            } else {
                io::stdout().write_all(&response)?;
            }
        }
    }
    Ok(())
}

fn emit_echo(echo: &Echo, payload: &[u8]) -> Result<()> {
    match echo {
        Echo::None => {}
        Echo::Stdout => io::stdout().write_all(payload)?,
        Echo::Stderr => io::stderr().write_all(payload)?,
        Echo::File(path) => fs::write(path, payload)?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    use afni_io::drive_afni::parse;
    use afni_io::plugout::{Acknowledgement, Limits, Server};

    use super::*;

    fn unused_port() -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.local_addr().unwrap().port()
    }

    fn limits() -> Limits {
        Limits {
            connect_timeout: Duration::from_secs(2),
            io_timeout: Duration::from_secs(2),
            ..Limits::default()
        }
    }

    #[test]
    fn afni_frontend_sends_known_raw_and_quit_commands_in_order() {
        let server = Server::bind(("127.0.0.1", 0), limits()).unwrap();
        let control_port = server.local_addr().unwrap().port();
        let data_port = unused_port();
        let receiver = thread::spawn(move || {
            let mut session = server.accept().unwrap();
            assert_eq!(session.registration().name, "frontend-test");
            for expected in ["REDRAW", "FUTURE_PLUGIN exact='raw text'"] {
                let message = session.receive().unwrap().unwrap();
                assert_eq!(message.drive_afni(), Some(expected));
                session.acknowledge(Acknowledgement::Ok).unwrap();
            }
            let quit = session.receive().unwrap().unwrap();
            assert_eq!(quit.drive_afni(), Some("QUIT"));
        });
        let options = cli::AfniOptions {
            host: "127.0.0.1".into(),
            control_port,
            data_port,
            name: "frontend-test".into(),
            commands: vec![
                parse("REDRAW").unwrap(),
                parse("FUTURE_PLUGIN exact='raw text'").unwrap(),
                parse("QUIT").unwrap(),
            ],
            limits: limits(),
            dry_run: false,
        };

        drive_afni(options).unwrap();
        receiver.join().unwrap();
    }

    #[test]
    fn afni_frontend_reports_a_bad_ack_with_command_context() {
        let server = Server::bind(("127.0.0.1", 0), limits()).unwrap();
        let control_port = server.local_addr().unwrap().port();
        let data_port = unused_port();
        let receiver = thread::spawn(move || {
            let mut session = server.accept().unwrap();
            let message = session.receive().unwrap().unwrap();
            assert_eq!(message.drive_afni(), Some("NO_SUCH_COMMAND"));
            session.acknowledge(Acknowledgement::Bad).unwrap();
        });
        let options = cli::AfniOptions {
            host: "127.0.0.1".into(),
            control_port,
            data_port,
            name: "frontend-test".into(),
            commands: vec![parse("NO_SUCH_COMMAND").unwrap()],
            limits: limits(),
            dry_run: false,
        };

        let error = drive_afni(options).unwrap_err();
        assert!(matches!(
            error,
            crate::Error::AfniCommandRejected {
                index: 1,
                ref command
            } if command == "NO_SUCH_COMMAND"
        ));
        receiver.join().unwrap();
    }
}
