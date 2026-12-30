use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    sync::atomic::{AtomicU64, Ordering},
};

/// Deletes its folder last, after the [`PrivateFolder`] is closed.
struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        for file in fs::read_dir(&self.0).unwrap() {
            fs::remove_file(file.unwrap().path()).unwrap();
        }
        fs::remove_dir(&self.0).unwrap();
    }
}

/// A private folder in the temporary folder, for the current user.
pub(crate) struct Temp(pub Arc<PrivateFolder>, Cleanup);

impl Temp {
    pub fn new() -> Self {
        let path = unused();
        let folder = open(&path).unwrap();
        Self(Arc::new(folder), Cleanup(path))
    }

    pub fn path(&self) -> &Path {
        self.0.path()
    }
}

fn unused() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "multilink-journal-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

/// The installed client trusts Windows and administrators only. Tests run
/// without administrator rights and need the current user as well.
fn open(path: &Path) -> io::Result<PrivateFolder> {
    #[cfg(windows)]
    return PrivateFolder::open_for(path, Some(&windows::current_user()));
    #[cfg(not(windows))]
    PrivateFolder::open(path)
}

fn refused(result: io::Result<PrivateFolder>) -> io::ErrorKind {
    result.err().expect("the folder must be refused").kind()
}

#[test]
fn a_new_folder_is_private_and_can_be_opened_again() {
    let path = unused();
    let folder = open(&path).unwrap();
    let _cleanup = Cleanup(path.clone());
    fs::write(folder.path().join("kept"), b"data").unwrap();
    drop(folder);
    let folder = open(&path).unwrap();
    assert_eq!(fs::read(folder.path().join("kept")).unwrap(), b"data");
}

#[test]
fn only_one_owner_can_hold_the_folder() {
    let dir = Temp::new();
    refused(open(dir.path()));
}

#[test]
fn a_folder_that_others_can_use_is_refused_and_not_changed() {
    let path = unused();
    fs::create_dir(&path).unwrap();
    let _cleanup = Cleanup(path.clone());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert_eq!(
        refused(PrivateFolder::open(&path)),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        refused(PrivateFolder::open(&path)),
        io::ErrorKind::PermissionDenied
    );
}

#[test]
fn relative_paths_files_and_missing_parents_are_refused() {
    assert_eq!(
        refused(open(Path::new("journal"))),
        io::ErrorKind::InvalidInput
    );
    let dir = Temp::new();
    let file = dir.path().join("file");
    fs::write(&file, b"").unwrap();
    refused(open(&file));
    refused(open(&unused().join("missing")));
}

#[test]
fn a_link_to_a_private_folder_is_refused() {
    let dir = Temp::new();
    let path = dir.path().to_owned();
    let Temp(folder, _cleanup) = dir;
    drop(folder);
    let link = unused();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&path, &link).unwrap();
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([&link, &path])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    );
    let result = open(&link);
    #[cfg(unix)]
    fs::remove_file(&link).unwrap();
    #[cfg(windows)]
    fs::remove_dir(&link).unwrap();
    let error = result.err().unwrap();
    assert!(error.to_string().contains("a link"), "{error}");
    open(&path).unwrap();
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    pub fn current_user() -> String {
        let mut token = null_mut();
        let mut user = [0u64; 32];
        let mut length = 0;
        // SAFETY: the token is closed once. The buffer is aligned, its size
        // is passed, and the SID in it lives until the end of this function.
        unsafe {
            assert_ne!(
                OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token),
                0
            );
            let ok = GetTokenInformation(
                token,
                TokenUser,
                user.as_mut_ptr().cast(),
                size_of_val(&user) as u32,
                &mut length,
            );
            CloseHandle(token);
            assert_ne!(ok, 0);
            acl::sid_text((*user.as_ptr().cast::<TOKEN_USER>()).User.Sid).unwrap()
        }
    }

    #[test]
    fn the_installed_client_does_not_trust_a_normal_user() {
        let dir = Temp::new();
        let path = dir.path().to_owned();
        let Temp(folder, _cleanup) = dir;
        drop(folder);
        assert_eq!(
            refused(PrivateFolder::open(&path)),
            io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn one_extra_reader_is_enough_to_refuse() {
        let user = current_user();
        for (extra, allowed) in [
            ("(A;OICI;FA;;;SY)", true),
            ("(D;;FA;;;S-1-5-32-546)", true),
            ("(A;;0x1;;;WD)", false),
            ("(A;OICIIO;FR;;;S-1-5-32-545)", false),
        ] {
            let path = unused();
            acl::create(&path, &format!("O:{user}D:P(A;OICI;FA;;;{user}){extra}")).unwrap();
            let _cleanup = Cleanup(path.clone());
            assert_eq!(open(&path).is_ok(), allowed, "{extra}");
        }
    }

    #[test]
    fn the_owner_must_be_trusted_too() {
        let path = unused();
        let user = current_user();
        // The owner is checked first, so the message tells the reason.
        acl::create(&path, &format!("O:{user}D:P(A;OICI;FA;;;{user})")).unwrap();
        let _cleanup = Cleanup(path.clone());
        let error = PrivateFolder::open(&path).err().unwrap();
        assert!(error.to_string().contains("owns it"), "{error}");
    }

    #[test]
    fn a_folder_without_any_access_list_is_refused() {
        let path = unused();
        acl::create(&path, &format!("O:{}D:NO_ACCESS_CONTROL", current_user())).unwrap();
        let _cleanup = Cleanup(path.clone());
        assert_eq!(refused(open(&path)), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn the_folder_cannot_be_swapped_while_it_is_open() {
        let dir = Temp::new();
        fs::rename(dir.path(), unused()).unwrap_err();
    }

    #[test]
    fn files_in_the_folder_are_private_too() {
        let dir = Temp::new();
        let path = dir.path().join("file");
        fs::write(&path, b"").unwrap();
        let file = fs::File::open(&path).unwrap();
        acl::check(&file, Some(&current_user())).unwrap();
        // The same user, but not among the accounts of the installed client.
        acl::check(&file, None).unwrap_err();
    }

    #[test]
    fn a_private_file_can_be_read() {
        let dir = Temp::new();
        fs::write(dir.path().join("client.toml"), b"12345").unwrap();
        assert_eq!(dir.0.read("client.toml", 5).unwrap(), b"12345");
        let error = dir.0.read("client.toml", 4).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
        let error = dir.0.read("missing", 5).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn only_plain_names_can_be_read() {
        let dir = Temp::new();
        let outside = Temp::new();
        fs::write(outside.path().join("file"), b"x").unwrap();
        fs::write(dir.path().join("file"), b"x").unwrap();
        let other = outside.path().file_name().unwrap().to_str().unwrap();
        for name in [
            "",
            ".",
            "..",
            "file:stream",
            "file.",
            "file ",
            "NUL",
            "C:file",
            &format!(r"..\{other}\file"),
            &format!("../{other}/file"),
            outside.path().join("file").to_str().unwrap(),
        ] {
            dir.0.read(name, 5).unwrap_err();
        }
    }

    #[test]
    fn a_file_that_others_can_use_is_refused() {
        let user = current_user();
        for (rules, allowed) in [
            (format!("O:{user}D:P(A;;FA;;;{user})(A;;FA;;;OW)"), true),
            (format!("O:{user}D:P(A;;FA;;;{user})(A;;FR;;;BU)"), false),
        ] {
            let dir = Temp::new();
            let path = dir.path().join("file");
            // Folders have the same rules, so make one to copy them from.
            let model = unused();
            acl::create(&model, &rules).unwrap();
            let _cleanup = Cleanup(model.clone());
            fs::write(&path, b"x").unwrap();
            acl::copy(&model, &path);
            let read = dir.0.read("file", 5);
            assert_eq!(read.is_ok(), allowed, "{rules}");
        }
    }

    #[test]
    fn links_and_folders_are_not_read() {
        let dir = Temp::new();
        let target = Temp::new();
        let link = dir.path().join("link");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([&link, target.path()])
            .stdout(std::process::Stdio::null())
            .status();
        assert!(made.unwrap().success());
        let result = dir.0.read("link", 5);
        fs::remove_dir(&link).unwrap();
        result.unwrap_err();
    }
}
