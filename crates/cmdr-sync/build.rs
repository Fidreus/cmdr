//! Sets the workspace's named platform cfgs (`cmdr_host`, through `cmdr-platform-cfg`), which
//! gate the host-only modules (`walk`, `content`) out of the browser build.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    cmdr_platform_cfg::emit();
}
