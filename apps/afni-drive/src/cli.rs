use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use afni_io::drive_afni::{ParseOptions, ParsedCommand, Registry, parse_with};
use afni_io::drivesuma::command::{Step, parse_command};
use afni_io::plugout::{DRIVE_AFNI_COMMAND_LIMIT, Limits};
use afni_io::talk::{PortEnv, Ports, offset_from_bloc, offset_from_env};

use crate::{Error, Result};

pub const AFNI_DRIVE_HELP: &str = r#"afni-drive — control AFNI-family viewers

Usage:
  afni-drive suma [options] -com ACTION [action options] [-com ACTION ...]
  afni-drive afni [options] -com 'DRIVE_AFNI COMMAND' [-com 'COMMAND' ...]
  afni-drive prompt [--terminal] [--title TITLE] --pause MESSAGE

Targets:
  suma            Drive AFNI SUMA or Sumaru through the DriveSuma protocol
  afni            Drive AFNI or afniru through legacy plugout TCP

AFNI connection options:
  -np OFFSET       AFNI named-port offset
  -npb BLOC        AFNI named-port bloc
  --host HOST      Target host (default 127.0.0.1)
  --control-port P Explicit plugout registration port
  --data-port P    Explicit plugout data port
  --name NAME      Informational plugout name (default afni-drive)
  --dry-run        Validate and print wire commands without connecting

Quote each AFNI -com value as one shell argument. A leading `DRIVE_AFNI ` is
accepted but not required. Unknown commands are preserved for AFNI plugins.

The suma-drive executable is a direct alias for `afni-drive suma`.
"#;

pub const SUMA_DRIVE_HELP: &str = r#"suma-drive — drive SUMA or Sumaru over NIML

Usage:
  suma-drive [options] -com ACTION [action options] [-com ACTION ...]
  suma-drive prompt [--terminal] [--title TITLE] --pause MESSAGE

Connection options:
  -np OFFSET       AFNI named-port offset
  -npb BLOC        AFNI named-port bloc
  --host HOST      Target host (default 127.0.0.1)
  --port PORT      Explicit target port (Rust extension)

Diagnostics:
  -echo_nel_stdout Print the generated NIML stream to stdout
  -echo_nel_stderr Print the generated NIML stream to stderr
  -echo_nel FILE   Write the generated NIML stream to FILE
  --dry-run        Generate output without opening a TCP connection
  -help, --help    Show this help

The default wire format is compatible with both AFNI SUMA and Sumaru's
--niml-suma/--niml-compat listener.
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frontend {
    AfniDrive,
    SumaDrive,
}

impl Frontend {
    pub fn program_name(self) -> &'static str {
        match self {
            Self::AfniDrive => "afni-drive",
            Self::SumaDrive => "suma-drive",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Self::AfniDrive => AFNI_DRIVE_HELP,
            Self::SumaDrive => SUMA_DRIVE_HELP,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub host: String,
    pub port: u16,
    pub steps: Vec<Step>,
    pub working_dir: PathBuf,
    pub connect_timeout: Duration,
    pub close_timeout: Duration,
    pub echo: Echo,
    pub dry_run: bool,
}

/// Explicit `afni-drive afni` invocation over legacy plugout TCP.
#[derive(Debug, Clone)]
pub struct AfniOptions {
    pub host: String,
    pub control_port: u16,
    pub data_port: u16,
    pub name: String,
    pub commands: Vec<ParsedCommand>,
    pub limits: Limits,
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Echo {
    None,
    Stdout,
    Stderr,
    File(PathBuf),
}

#[derive(Debug, Clone)]
pub enum Invocation {
    Drive(Options),
    DriveAfni(AfniOptions),
    Prompt(Vec<String>),
    Help,
    Version,
}

pub fn parse_env(frontend: Frontend) -> Result<Invocation> {
    parse_for(
        frontend,
        env::args_os().skip(1).collect(),
        env::current_dir()?,
    )
}

pub fn parse_for(
    frontend: Frontend,
    mut args: Vec<OsString>,
    working_dir: PathBuf,
) -> Result<Invocation> {
    if frontend == Frontend::AfniDrive {
        let first = args.first().and_then(|arg| arg.to_str());
        match first {
            None => return Ok(Invocation::Help),
            Some("suma") => {
                args.remove(0);
            }
            Some("afni") => {
                args.remove(0);
                return parse_afni(args);
            }
            Some("prompt" | "-help" | "--help" | "-h" | "-version" | "--version") => {}
            Some(other) => {
                return Err(Error::Usage(format!(
                    "unknown afni-drive command {other:?}; use `afni-drive suma ...` for DriveSuma commands"
                )));
            }
        }
    }
    parse(args, working_dir)
}

fn parse_afni(args: Vec<OsString>) -> Result<Invocation> {
    let args = args
        .into_iter()
        .map(|arg| {
            arg.into_string()
                .map_err(|_| Error::Usage("arguments must be valid UTF-8".into()))
        })
        .collect::<Result<Vec<_>>>()?;
    if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "-help" | "--help" | "-h"))
    {
        return Ok(Invocation::Help);
    }
    if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "-version" | "--version"))
    {
        return Ok(Invocation::Version);
    }

    let mut host = "127.0.0.1".to_owned();
    let mut control_port = None;
    let mut data_port = None;
    let mut np = None;
    let mut npb = None;
    let mut name = "afni-drive".to_owned();
    let mut command_text = Vec::new();
    let mut dry_run = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "-np" => np = Some(number(&args, &mut index, "-np")?),
            "-npb" => npb = Some(number(&args, &mut index, "-npb")?),
            "--host" => host = value(&args, &mut index, "--host")?,
            "--control-port" => {
                control_port = Some(nonzero_port(&args, &mut index, "--control-port")?)
            }
            "--data-port" => data_port = Some(nonzero_port(&args, &mut index, "--data-port")?),
            "--name" => name = value(&args, &mut index, "--name")?,
            "--dry-run" => {
                dry_run = true;
                index += 1;
            }
            "-com" => command_text.push(value(&args, &mut index, "-com")?),
            unknown => {
                return Err(Error::Usage(format!(
                    "unknown AFNI option {unknown:?}; quote each -com command as one argument"
                )));
            }
        }
    }
    if command_text.is_empty() {
        return Err(Error::Usage("at least one -com command is required".into()));
    }
    if np.is_some() && npb.is_some() {
        return Err(Error::Usage("-np and -npb are mutually exclusive".into()));
    }
    if name.is_empty() || name.chars().any(char::is_whitespace) {
        return Err(Error::Usage(
            "--name must be one non-whitespace token".into(),
        ));
    }

    let offset = if let Some(bloc) = npb {
        Some(offset_from_bloc(bloc)?)
    } else if let Some(offset) = np {
        Some(offset)
    } else {
        offset_from_env(|variable| env::var(variable).ok())?
    };
    let port_env = PortEnv::from_lookup(|variable| env::var(variable).ok());
    let ports = Ports::with_env(offset, &port_env)?;
    let registry = Registry::with_documented_plugins();
    let commands = command_text
        .into_iter()
        .map(|command| {
            let parsed = parse_with(command, &registry, ParseOptions::default())
                .map_err(|error| Error::Usage(format!("invalid DRIVE_AFNI command: {error}")))?;
            if parsed.wire_command().len() >= DRIVE_AFNI_COMMAND_LIMIT {
                return Err(Error::Usage(format!(
                    "DRIVE_AFNI command is {} bytes; the legacy limit is {}",
                    parsed.wire_command().len(),
                    DRIVE_AFNI_COMMAND_LIMIT - 1
                )));
            }
            Ok(parsed)
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(Invocation::DriveAfni(AfniOptions {
        host,
        control_port: control_port.unwrap_or_else(|| ports.plugout_control()),
        data_port: data_port.unwrap_or_else(|| ports.plugout_drive()),
        name,
        commands,
        limits: Limits::default(),
        dry_run,
    }))
}

pub fn parse(args: Vec<OsString>, working_dir: PathBuf) -> Result<Invocation> {
    let args = args
        .into_iter()
        .map(|arg| {
            arg.into_string()
                .map_err(|_| Error::Usage("arguments must be valid UTF-8".into()))
        })
        .collect::<Result<Vec<_>>>()?;
    if matches!(args.first().map(String::as_str), Some("prompt")) {
        return Ok(Invocation::Prompt(args[1..].to_vec()));
    }
    if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "-help" | "--help" | "-h"))
    {
        return Ok(Invocation::Help);
    }
    if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "-version" | "--version"))
    {
        return Ok(Invocation::Version);
    }

    let mut host = "127.0.0.1".to_string();
    let mut direct_port = None;
    let mut np = None;
    let mut npb = None;
    let mut echo = Echo::None;
    let mut dry_run = false;
    let mut blocks: Vec<Vec<String>> = Vec::new();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "-np" => np = Some(number(&args, &mut index, "-np")?),
            "-npb" => npb = Some(number(&args, &mut index, "-npb")?),
            "--host" => host = value(&args, &mut index, "--host")?,
            "--port" => direct_port = Some(number(&args, &mut index, "--port")?),
            "-echo_nel_stdout" => {
                echo = Echo::Stdout;
                index += 1;
            }
            "-echo_nel_stderr" => {
                echo = Echo::Stderr;
                index += 1;
            }
            "-echo_nel" => {
                echo = match value(&args, &mut index, "-echo_nel")?.as_str() {
                    "stdout" => Echo::Stdout,
                    "stderr" => Echo::Stderr,
                    path => Echo::File(PathBuf::from(path)),
                };
            }
            "--dry-run" => {
                dry_run = true;
                index += 1;
            }
            "-com" => {
                index += 1;
                let start = index;
                while index < args.len() && args[index] != "-com" {
                    index += 1;
                }
                if start == index {
                    return Err(Error::Usage("-com requires an action".into()));
                }
                blocks.push(args[start..index].to_vec());
            }
            unknown => return Err(Error::Usage(format!("unknown option {unknown:?}"))),
        }
    }
    if blocks.is_empty() {
        return Err(Error::Usage("at least one -com action is required".into()));
    }
    if np.is_some() && npb.is_some() {
        return Err(Error::Usage("-np and -npb are mutually exclusive".into()));
    }
    if direct_port.is_some() && (np.is_some() || npb.is_some()) {
        return Err(Error::Usage(
            "--port cannot be combined with -np or -npb".into(),
        ));
    }

    let offset = if let Some(bloc) = npb {
        Some(offset_from_bloc(bloc)?)
    } else if let Some(offset) = np {
        Some(offset)
    } else {
        offset_from_env(|name| env::var(name).ok())?
    };
    let port_env = PortEnv::from_lookup(|name| env::var(name).ok());
    let port = direct_port.unwrap_or(Ports::with_env(offset, &port_env)?.drivesuma());
    let steps = blocks
        .iter()
        .map(|block| parse_command(block, &working_dir).map_err(Error::from))
        .collect::<Result<Vec<_>>>()?;

    Ok(Invocation::Drive(Options {
        host,
        port,
        steps,
        working_dir,
        connect_timeout: timeout_env("SUMA_DriveSumaMaxWait", 300.0),
        close_timeout: timeout_env("SUMA_DriveSumaMaxCloseWait", 5.0),
        echo,
        dry_run,
    }))
}

fn value(args: &[String], index: &mut usize, name: &str) -> Result<String> {
    *index += 1;
    let value = args
        .get(*index)
        .cloned()
        .ok_or_else(|| Error::Usage(format!("{name} requires a value")))?;
    *index += 1;
    Ok(value)
}

fn number(args: &[String], index: &mut usize, name: &str) -> Result<u16> {
    let value = value(args, index, name)?;
    value
        .parse()
        .map_err(|_| Error::Usage(format!("{name} requires an integer, found {value:?}")))
}

fn nonzero_port(args: &[String], index: &mut usize, name: &str) -> Result<u16> {
    let port = number(args, index, name)?;
    if port == 0 {
        return Err(Error::Usage(format!("{name} requires a nonzero port")));
    }
    Ok(port)
}

fn timeout_env(name: &str, default_seconds: f64) -> Duration {
    env::var(name)
        .ok()
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
        .map(Duration::from_secs_f64)
        .unwrap_or_else(|| Duration::from_secs_f64(default_seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fatcat_invocation_and_port_bloc() {
        let args = strings(&[
            "-npb",
            "12",
            "-com",
            "surf_cont",
            "-surf_label",
            "Net_000.gii",
            "-switch_cmap",
            "ROI_i32",
            "-Dim",
            "0.3",
        ]);
        let Invocation::Drive(options) = parse(args, PathBuf::from("/demo")).unwrap() else {
            panic!("expected drive invocation")
        };
        assert_eq!(options.port, 1320);
        assert_eq!(options.steps.len(), 1);
    }

    #[test]
    fn legacy_echo_stream_names_are_not_treated_as_files() {
        let args = strings(&["-echo_nel", "stdout", "-com", "kill_suma"]);
        let Invocation::Drive(options) = parse(args, PathBuf::from("/demo")).unwrap() else {
            panic!("expected drive invocation")
        };
        assert_eq!(options.echo, Echo::Stdout);
    }

    #[test]
    fn unified_frontend_selects_suma_explicitly() {
        let args = strings(&["suma", "-npb", "12", "-com", "kill_suma"]);
        let Invocation::Drive(options) =
            parse_for(Frontend::AfniDrive, args, PathBuf::from("/demo")).unwrap()
        else {
            panic!("expected drive invocation")
        };
        assert_eq!(options.port, 1320);
    }

    #[test]
    fn suma_alias_accepts_legacy_arguments_without_a_subcommand() {
        let args = strings(&["-npb", "12", "-com", "kill_suma"]);
        assert!(matches!(
            parse_for(Frontend::SumaDrive, args, PathBuf::from("/demo")).unwrap(),
            Invocation::Drive(_)
        ));
    }

    #[test]
    fn unified_afni_frontend_parses_known_and_raw_commands() {
        let args = strings(&[
            "afni",
            "--control-port",
            "17001",
            "--data-port",
            "17002",
            "--name",
            "test-driver",
            "-com",
            "SET_DICOM_XYZ A 7 12 2",
            "-com",
            "FUTURE_PLUGIN exact='raw text'",
        ]);
        let Invocation::DriveAfni(options) =
            parse_for(Frontend::AfniDrive, args, PathBuf::from("/demo")).unwrap()
        else {
            panic!("expected AFNI drive invocation")
        };
        assert_eq!(options.control_port, 17001);
        assert_eq!(options.data_port, 17002);
        assert_eq!(options.name, "test-driver");
        assert_eq!(options.commands.len(), 2);
        assert_eq!(options.commands[0].wire_command(), "SET_DICOM_XYZ A 7 12 2");
        assert_eq!(
            options.commands[1].wire_command(),
            "FUTURE_PLUGIN exact='raw text'"
        );
    }

    #[test]
    fn unified_afni_frontend_uses_named_port_bloc() {
        let args = strings(&["afni", "-npb", "12", "-com", "REDRAW"]);
        let Invocation::DriveAfni(options) =
            parse_for(Frontend::AfniDrive, args, PathBuf::from("/demo")).unwrap()
        else {
            panic!("expected AFNI drive invocation")
        };
        assert_eq!(options.control_port, 1321);
        assert_eq!(options.data_port, 1328);
    }

    #[test]
    fn unified_afni_frontend_rejects_unquoted_command_words() {
        let args = strings(&["afni", "-com", "SET_DICOM_XYZ", "7", "12", "2"]);
        let error = parse_for(Frontend::AfniDrive, args, PathBuf::from("/demo")).unwrap_err();
        assert!(error.to_string().contains("quote each -com command"));
    }

    #[test]
    fn unified_afni_frontend_enforces_the_legacy_command_limit() {
        let oversized = "X".repeat(DRIVE_AFNI_COMMAND_LIMIT);
        let args = vec![
            OsString::from("afni"),
            OsString::from("-com"),
            OsString::from(oversized),
        ];
        let error = parse_for(Frontend::AfniDrive, args, PathBuf::from("/demo")).unwrap_err();
        assert!(error.to_string().contains("legacy limit"));
    }

    fn strings(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }
}
