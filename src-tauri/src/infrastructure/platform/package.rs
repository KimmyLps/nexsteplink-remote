use std::path::PathBuf;

/// The folder Windows keeps for this app when it was installed as a package, for example from
/// the Microsoft Store. `None` for every other installation.
///
/// Windows redirects new files under `AppData` for packaged apps but opens existing ones in
/// place. A database left by the ordinary installer would then have its write-ahead log in
/// another folder, so a packaged app must not share that database.
pub fn package_data_dir() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    let folder = PathBuf::from(local).join("Packages").join(family_name()?);
    Some(folder.join("LocalState"))
}

/// Whether Windows installed this app as a package.
pub fn is_packaged() -> bool {
    family_name().is_some()
}

#[cfg(windows)]
fn family_name() -> Option<String> {
    use windows_sys::Win32::{
        Foundation::ERROR_SUCCESS,
        Storage::Packaging::Appx::{GetCurrentPackageFamilyName, PACKAGE_FAMILY_NAME_MAX_LENGTH},
    };
    let mut name = [0u16; PACKAGE_FAMILY_NAME_MAX_LENGTH as usize + 1];
    let mut length = name.len() as u32;
    // SAFETY: `name` is writable for `length` characters, which the call never exceeds.
    let result = unsafe { GetCurrentPackageFamilyName(&mut length, name.as_mut_ptr()) };
    // The length includes the terminator. Without a package the call fails.
    (result == ERROR_SUCCESS && length > 1)
        .then(|| String::from_utf16(&name[..length as usize - 1]).ok())
        .flatten()
}

#[cfg(not(windows))]
fn family_name() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_ordinary_process_has_no_package() {
        assert_eq!(super::package_data_dir(), None);
        assert!(!super::is_packaged());
    }
}
