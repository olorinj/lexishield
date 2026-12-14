fn main() {
    if let Err(err) = slint_build::compile("ui/app.slint") {
        panic!("Failed to compile Slint UI (ui/app.slint): {err}");
    }
}
