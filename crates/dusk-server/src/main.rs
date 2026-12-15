//! Thin executable for the shared server CLI and supervisor library.
fn main() -> std::process::ExitCode {
    dusk_platform::run_main(dusk_server::main)
}
