//! Gives the Windows executable Horizon's icon and its stack, as horizon-client's
//! (`packaging/windows/exe.rs`), and writes the Lua host's package beside the executable, where
//! the loader finds the built-in mod.
use std::env;
use std::path::{Path, PathBuf};

#[path = "../../packaging/windows/exe.rs"]
mod windows_exe;

#[allow(dead_code)]
#[path = "../event-horizon-lua/src/package.rs"]
mod lua_package;

#[allow(dead_code)]
#[path = "../event-horizon-dev-tools/src/package.rs"]
mod dev_tools_package;

fn main() {
    windows_exe::resources("event-horizon");
    println!("cargo:rerun-if-changed=../event-horizon-lua/src/package.rs");
    println!("cargo:rerun-if-changed=../event-horizon-dev-tools/src/package.rs");
    // OUT_DIR is `<target>/<profile>/build/<package>-<hash>/out` (cargo before 1.100) or
    // `<target>/<profile>/build/<package>/<hash>/out` (1.100's layout), and with `--target` it is
    // under `<target>/<triple>/`. The executable goes in the profile folder, the parent of the
    // nearest `build` folder above OUT_DIR, whichever depth the package folder has.
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let profile = out
        .ancestors()
        .find(|dir| dir.file_name().is_some_and(|name| name == "build"))
        .and_then(Path::parent)
        .expect("OUT_DIR has a `build` folder, whose parent is the profile folder");
    let dir = profile.join("horizon-native-mods").join(lua_package::ID);
    lua_package::write_to(&dir).expect("the Lua host's package can be written");
    let dev_dir = profile
        .join("horizon-native-mods")
        .join(dev_tools_package::ID);
    dev_tools_package::write_to(&dev_dir).expect("the developer tools' package can be written");
}
