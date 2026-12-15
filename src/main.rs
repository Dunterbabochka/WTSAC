#![windows_subsystem = "windows"]

#[macro_use]
mod i18n;
mod backup;
mod dds;
mod engine;
mod gui;
mod pixels;
mod smoke;
#[cfg(test)]
mod tests;
mod tree;
fn main() -> std::process::ExitCode {
    let result = if std::env::args_os().any(|a| a == "--self-test") {
        gui::check();
        smoke::run().map_err(|e| format!("{e:#}"))
    } else {
        gui::run().map_err(|e| e.to_string())
    };
    if let Err(message) = result {
        if std::env::args_os().any(|a| a == "--self-test") {
            eprintln!("{message}");
        } else {
            rfd::MessageDialog::new()
                .set_title("WTSAC")
                .set_level(rfd::MessageLevel::Error)
                .set_description(message)
                .show();
        }
        std::process::ExitCode::FAILURE
    } else {
        std::process::ExitCode::SUCCESS
    }
}
