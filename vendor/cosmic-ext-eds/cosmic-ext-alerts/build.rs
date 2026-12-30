// libecal and libedataserver ship without their unversioned development links on a desktop install,
// so the service links the runtime libraries by their full names.
fn main() {
    println!("cargo:rustc-link-arg=-Wl,--no-as-needed");
    println!("cargo:rustc-link-arg=-l:libecal-2.0.so.3");
    // Its number differs between systems: 27 on Debian and Ubuntu, 28 on Fedora 45.
    println!("cargo:rerun-if-env-changed=EDATASERVER_SONAME");
    let eds = std::env::var("EDATASERVER_SONAME").unwrap_or("libedataserver-1.2.so.27".into());
    println!("cargo:rustc-link-arg=-l:{eds}");
    println!("cargo:rustc-link-lib=dylib=gio-2.0");
    println!("cargo:rustc-link-lib=dylib=gobject-2.0");
    println!("cargo:rustc-link-lib=dylib=glib-2.0");
}
