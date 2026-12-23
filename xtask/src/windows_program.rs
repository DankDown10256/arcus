//! Arcus as it is installed on Windows. Chromium's sandbox needs the program to be CEF's `bootstrap.exe`, which loads
//! the library with its own name: under the name `arcus.exe` it starts `arcus.dll`.

use std::{fs, path::Path, process::Command};

use crate::{Result, icon};

/// Arcus's code as that library. What is for the linker comes last, see `delay_libraries`.
pub const BUILD: [&str; 7] = ["rustc", "--release", "--package", "arcus", "--lib", "--crate-type", "cdylib"];

/// Libraries that are only loaded when they are first used. Most of Chromium's helpers never do, and the locked up ones
/// may not be allowed to. From `CEF_DELAYLOAD_FLAGS` in CEF's `cef_variables.cmake`, with GPUI's own.
const DELAYED: [&str; 22] = [
    "libcef.dll",
    "advapi32.dll",
    "api-ms-win-core-winrt-error-l1-1-0.dll",
    "api-ms-win-core-winrt-l1-1-0.dll",
    "api-ms-win-shcore-scaling-l1-1-1.dll",
    "combase.dll",
    "comctl32.dll",
    "d3d11.dll",
    "dcomp.dll",
    "dwmapi.dll",
    "dwrite.dll",
    "dxgi.dll",
    "gdi32.dll",
    "icuuc.dll",
    "imm32.dll",
    "ole32.dll",
    "oleaut32.dll",
    "shell32.dll",
    "uiautomationcore.dll",
    "user32.dll",
    "userenv.dll",
    "winmm.dll",
];

/// Windows gives a program's first thread what its file asks for, which is 1 MiB in CEF's. Chromium's helpers run on it
/// and need the 8 MiB that CEF sets for its other programs.
const STACK: u64 = 8 * 1024 * 1024;

/// The last arguments of the build.
pub fn delay_libraries(cargo: &mut Command) {
    cargo.arg("--");
    for library in DELAYED {
        cargo.arg("-C").arg(format!("link-arg=/DELAYLOAD:{library}"));
    }
}

/// Puts `arcus.exe` next to the library, in the folder of the build.
pub fn make(built: &Path) -> Result {
    let mut program = fs::read(built.join("bootstrap.exe"))?;
    set_stack(&mut program).ok_or("CEF's bootstrap.exe isn't a 64-bit Windows program")?;
    icon::set(&mut program).ok_or("couldn't put Arcus's icon in CEF's bootstrap.exe")?;
    let to = built.join("arcus.exe");
    // Not written over: Cargo may have the same file under another name.
    if to.exists() {
        fs::remove_file(&to)?;
    }
    fs::write(to, program)?;
    Ok(())
}

/// Changes SizeOfStackReserve in the header, as Microsoft's `editbin /STACK` does.
fn set_stack(program: &mut [u8]) -> Option<()> {
    let header = u32::from_le_bytes(program.get(0x3C..0x40)?.try_into().ok()?) as usize;
    let optional = header + 24;
    if program.get(header..header + 4)? != b"PE\0\0" || program.get(optional..optional + 2)? != [0x0B, 0x02] {
        return None;
    }
    program.get_mut(optional + 72..optional + 80)?.copy_from_slice(&STACK.to_le_bytes());
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stack_is_set_in_the_header() {
        let mut program = vec![0; 256];
        program[0x3C] = 0x80;
        program[0x80..0x84].copy_from_slice(b"PE\0\0");
        program[0x98..0x9A].copy_from_slice(&[0x0B, 0x02]);
        assert!(set_stack(&mut program).is_some());
        assert_eq!(program[0xE0..0xE8], STACK.to_le_bytes());
        assert!(set_stack(&mut [0; 256]).is_none());
        assert!(set_stack(&mut [0; 8]).is_none());
    }
}
