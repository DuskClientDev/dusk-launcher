//! Gives the Windows executable Dusk's icon and its stack, as dusk-client's
//! (`packaging/windows/exe.rs`).
#[path = "../../packaging/windows/exe.rs"]
mod windows_exe;

fn main() {
    windows_exe::resources("dusk-official");
}
