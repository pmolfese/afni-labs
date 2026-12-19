use std::io::{self, IsTerminal, Write};

use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptOptions {
    pub title: String,
    pub message: String,
    pub terminal: bool,
}

pub fn parse(args: &[String]) -> Result<PromptOptions> {
    let mut title = "afni-drive".to_string();
    let mut terminal = false;
    let mut message = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--terminal" => {
                terminal = true;
                index += 1;
            }
            "--title" => {
                title = args
                    .get(index + 1)
                    .cloned()
                    .ok_or_else(|| Error::Usage("--title requires a value".into()))?;
                index += 2;
            }
            "--pause" | "-pause" => {
                if index + 1 >= args.len() {
                    return Err(Error::Usage("--pause requires a message".into()));
                }
                message = Some(args[index + 1..].join(" "));
                break;
            }
            unknown => return Err(Error::Usage(format!("unknown prompt option {unknown:?}"))),
        }
    }
    Ok(PromptOptions {
        title,
        message: message.ok_or_else(|| Error::Usage("prompt requires --pause MESSAGE".into()))?,
        terminal,
    })
}

/// Show the prompt and return the `prompt_user`-compatible stdout value.
pub fn run(options: &PromptOptions) -> Result<bool> {
    if options.terminal || !io::stdin().is_terminal() && display_unavailable() {
        terminal_prompt(options)
    } else {
        Ok(matches!(
            MessageDialog::new()
                .set_title(&options.title)
                .set_description(&options.message)
                .set_level(MessageLevel::Info)
                .set_buttons(MessageButtons::OkCancel)
                .show(),
            MessageDialogResult::Ok | MessageDialogResult::Yes
        ))
    }
}

fn terminal_prompt(options: &PromptOptions) -> Result<bool> {
    eprintln!("\n{}\n\n{}\n", options.title, options.message);
    eprint!("Press Enter to continue, or type q to cancel: ");
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(!matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "q" | "quit" | "n" | "no"
    ))
}

fn display_unavailable() -> bool {
    cfg!(target_os = "linux")
        && std::env::var_os("DISPLAY").is_none()
        && std::env::var_os("WAYLAND_DISPLAY").is_none()
}
