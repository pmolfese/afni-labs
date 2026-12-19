use std::process::ExitCode;

fn main() -> ExitCode {
    afni_drive::entry::main_entry(afni_drive::cli::Frontend::AfniDrive)
}
