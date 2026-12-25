//! Reading and deleting the folder Blender ran in, as if whatever ran there meant harm.
//!
//! A Blender that a file has taken over can leave anything in its folder: a link to one of the person's
//! files under the name of the result, a pipe that never ends, a huge file, folders thousands deep, or a
//! link in place of the folder itself. BetterStudio isn't in any sandbox, so it must not be led out of
//! the folder by them. No link is followed here, neither to read nor to delete.

use std::io::{self, Read};
use std::path::Path;

/// What is in the file `name` in `folder`: an ordinary file of at most `most` bytes, or an error.
/// It is [`io::ErrorKind::FileTooLarge`] for a bigger one.
pub(super) fn read(folder: &Path, name: &str, most: u64) -> io::Result<Vec<u8>> {
    let file = system::open(folder, name)?;
    let found = file.metadata()?;
    if !found.is_file() || !system::has_one_name(&file)? {
        return Err(io::Error::other(format!("{name} isn't an ordinary file")));
    }
    if found.len() > most {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let mut bytes = Vec::new();
    // It could still grow.
    file.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

/// Deletes `folder` with all that is in it. Whatever ran there can see to it that something can't be deleted.
/// On macOS and Linux what was closed to its owner is opened again, what still can't be deleted stays (such
/// as, without a sandbox, a file that macOS was told to keep), and the rest goes. On Windows nothing is opened
/// again, and the first thing that can't be deleted ends it, so more can stay.
pub(super) fn remove(folder: &Path) -> io::Result<()> {
    system::remove(folder)
}

#[cfg(unix)]
mod system {
    use std::ffi::CString;
    use std::fs::{self, File};
    use std::hash::{BuildHasher, Hasher, RandomState};
    use std::io;
    #[cfg(target_os = "linux")]
    use std::os::fd::AsRawFd;
    use std::os::fd::OwnedFd;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    use rustix::fs::{
        AtFlags, CWD, Dir, Mode, OFlags, chmodat, fchmod, openat, renameat, unlinkat,
    };

    pub fn open(folder: &Path, name: &str) -> io::Result<File> {
        let folder = open_folder(CWD, folder)?;
        // Without `NONBLOCK`, opening a pipe waits for someone to write to it.
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        Ok(openat(&folder, name, flags, Mode::empty())?.into())
    }

    /// Whether the file has no second name, which could be that of a file elsewhere.
    pub fn has_one_name(file: &File) -> io::Result<bool> {
        Ok(file.metadata()?.nlink() == 1)
    }

    fn open_folder(
        within: impl std::os::fd::AsFd,
        name: impl rustix::path::Arg,
    ) -> io::Result<OwnedFd> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        Ok(openat(within, name, flags, Mode::empty())?)
    }

    /// The same, also for a folder that its owner was shut out of, which is opened to them again.
    fn reopen_folder(
        within: impl std::os::fd::AsFd + Copy,
        name: impl rustix::path::Arg + Copy,
    ) -> io::Result<OwnedFd> {
        let opened = match open_folder(within, name) {
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                let_the_owner_in(within, name)?;
                open_folder(within, name)?
            }
            opened => opened?,
        };
        // It may be open only to look at. If this fails, so does what comes next.
        let _ = fchmod(&opened, Mode::RWXU);
        Ok(opened)
    }

    /// Without following a link, which could be in the folder's place by now.
    #[cfg(not(target_os = "linux"))]
    fn let_the_owner_in(
        within: impl std::os::fd::AsFd,
        name: impl rustix::path::Arg,
    ) -> io::Result<()> {
        Ok(chmodat(
            within,
            name,
            Mode::RWXU,
            AtFlags::SYMLINK_NOFOLLOW,
        )?)
    }

    /// Linux can only do that by way of the folder itself, opened for nothing but its place.
    #[cfg(target_os = "linux")]
    fn let_the_owner_in(
        within: impl std::os::fd::AsFd,
        name: impl rustix::path::Arg,
    ) -> io::Result<()> {
        let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let place = openat(within, name, flags, Mode::empty())?;
        let place = format!("/proc/self/fd/{}", place.as_raw_fd());
        Ok(chmodat(CWD, place, Mode::RWXU, AtFlags::empty())?)
    }

    fn names_in(folder: &OwnedFd) -> io::Result<Vec<CString>> {
        let mut names = Vec::new();
        for entry in Dir::read_from(folder)? {
            let name = entry?.file_name().to_owned();
            if ![c".", c".."].contains(&name.as_c_str()) {
                names.push(name);
            }
        }
        Ok(names)
    }

    /// Not `fs::remove_dir_all`: that goes down one call deeper with each folder, and enough of them
    /// end the whole daemon. Here a folder that isn't empty is moved up first, so nothing gets deeper.
    pub fn remove(folder: &Path) -> io::Result<()> {
        let top = match reopen_folder(CWD, folder) {
            Ok(top) => top,
            // Something else is in its place, such as a link. Only that goes.
            Err(_) => return fs::remove_file(folder),
        };
        let mut names = names_in(&top)?;
        let mut left = Ok(());
        let new = RandomState::new().build_hasher().finish();
        let mut moved = 0_u64;
        while let Some(name) = names.pop() {
            if unlinkat(&top, &name, AtFlags::empty()).is_ok() {
                continue;
            }
            let emptied = reopen_folder(&top, &name).and_then(|inner| {
                let mut stuck: io::Result<()> = Ok(());
                for child in names_in(&inner)? {
                    if unlinkat(&inner, &child, AtFlags::empty()).is_err()
                        && unlinkat(&inner, &child, AtFlags::REMOVEDIR).is_err()
                    {
                        moved += 1;
                        let up = CString::new(format!("{new:x}-{moved}"))?;
                        // A folder that is closed can't be moved either.
                        let moves = renameat(&inner, &child, &top, &up).or_else(|_| {
                            let_the_owner_in(&inner, child.as_c_str())?;
                            Ok::<_, io::Error>(renameat(&inner, &child, &top, &up)?)
                        });
                        match moves {
                            Ok(()) => names.push(up),
                            Err(err) => stuck = Err(err),
                        }
                    }
                }
                stuck?;
                Ok(unlinkat(&top, &name, AtFlags::REMOVEDIR)?)
            });
            if emptied.is_err() {
                left = emptied;
            }
        }
        left.and_then(|()| fs::remove_dir(folder))
    }
}

#[cfg(windows)]
mod system {
    use std::fs::{self, File, OpenOptions};
    use std::io;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
        GetFileInformationByHandle,
    };

    pub fn open(folder: &Path, name: &str) -> io::Result<File> {
        // While it is open like this, nobody can put another one in its place.
        let held = open_itself(folder)?;
        if !held.metadata()?.is_dir() {
            return Err(io::Error::other("its folder isn't one any more"));
        }
        open_itself(&folder.join(name))
    }

    /// Opens what is there itself, never what it links to.
    fn open_itself(path: &Path) -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::other("a link is in its place"));
        }
        Ok(file)
    }

    /// Whether the file has no second name, which could be that of a file elsewhere.
    pub fn has_one_name(file: &File) -> io::Result<bool> {
        let mut found = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is open for as long as `file` is, and `found` is what the call fills.
        let is_known = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut found) };
        if is_known == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(found.nNumberOfLinks == 1)
    }

    /// On Windows the standard library follows no link here, and goes no call deeper with each folder.
    pub fn remove(folder: &Path) -> io::Result<()> {
        fs::remove_dir_all(folder)
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};

    use super::*;

    #[test]
    fn an_ordinary_file_is_read_up_to_its_limit() {
        let folder = tempfile::tempdir().unwrap();
        let missing = read(folder.path(), "a", 3).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        fs::write(folder.path().join("a"), "abc").unwrap();
        assert_eq!(read(folder.path(), "a", 3).unwrap(), b"abc");
        let too_big = read(folder.path(), "a", 2).unwrap_err();
        assert_eq!(too_big.kind(), io::ErrorKind::FileTooLarge);
        // Huge, though it takes no room on most disks (Windows wants to have it). Its length is enough to refuse it.
        let huge = File::create(folder.path().join("huge")).unwrap();
        huge.set_len(1 << 30).unwrap();
        let too_big = read(folder.path(), "huge", 100).unwrap_err();
        assert_eq!(too_big.kind(), io::ErrorKind::FileTooLarge);
        fs::create_dir(folder.path().join("folder")).unwrap();
        assert!(read(folder.path(), "folder", 100).is_err());
    }

    #[test]
    fn a_second_name_of_a_private_file_isnt_read() {
        let folder = tempfile::tempdir().unwrap();
        let private = tempfile::tempdir().unwrap();
        fs::write(private.path().join("private"), "secret").unwrap();
        fs::hard_link(private.path().join("private"), folder.path().join("a")).unwrap();
        assert!(read(folder.path(), "a", 100).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_isnt_waited_for() {
        let folder = tempfile::tempdir().unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(folder.path().join("a"))
            .status();
        assert!(made.unwrap().success());
        // It would never come back from here.
        assert!(read(folder.path(), "a", 100).is_err());
    }

    /// Links `at` to the folder or file `to`. On Windows a folder gets a junction, which needs no rights.
    /// `mklink` takes a `/` in a path for an option.
    fn link(to: &Path, at: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
        #[cfg(windows)]
        {
            let mut mklink = std::process::Command::new("cmd");
            let made = mklink.args(["/c", "mklink", "/J"]).arg(at).arg(to).output();
            let made = made.unwrap();
            assert!(made.status.success(), "{made:?}");
        }
    }

    #[test]
    fn no_link_is_followed_to_read_or_to_delete() {
        let outside = tempfile::tempdir().unwrap();
        let private = outside.path().join("private");
        fs::create_dir(&private).unwrap();
        fs::write(private.join("a"), "secret").unwrap();
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("run");

        // Links in it, at the top and deeper down.
        let deeper = folder.join("deep").join("er");
        fs::create_dir_all(&deeper).unwrap();
        link(&private, &folder.join("linked"));
        link(&private, &deeper.join("linked"));
        #[cfg(unix)]
        {
            link(&private.join("a"), &folder.join("a"));
            assert!(read(&folder, "a", 100).is_err());
        }
        assert!(read(&folder, "linked", 100).is_err());
        remove(&folder).unwrap();
        assert!(!folder.exists());

        // One in place of the folder itself.
        link(&private, &folder);
        assert!(read(&folder, "a", 100).is_err());
        let _ = remove(&folder);
        #[cfg(unix)]
        assert!(fs::symlink_metadata(&folder).is_err(), "the link goes");
        assert_eq!(fs::read(private.join("a")).unwrap(), b"secret");
    }

    /// For the administrator no folder is closed, so run as one this shows nothing.
    #[cfg(unix)]
    #[test]
    fn folders_that_were_closed_to_their_owner_go() {
        use std::os::unix::fs::PermissionsExt;
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("run");
        for mode in [0, 0o100, 0o300, 0o500] {
            let inner = folder.join("inner").join("er");
            fs::create_dir_all(&inner).unwrap();
            fs::write(inner.join("copy"), "").unwrap();
            for closed in [&inner, &folder.join("inner"), &folder] {
                fs::set_permissions(closed, fs::Permissions::from_mode(mode)).unwrap();
            }
            remove(&folder).unwrap();
            assert!(!folder.exists(), "{mode:o}");
        }
    }

    /// `fs::remove_dir_all` runs out of its stack here, or of open files.
    #[cfg(unix)]
    #[test]
    fn folders_thousands_deep_go() {
        use std::os::unix::fs::PermissionsExt;
        let place = tempfile::tempdir().unwrap();
        let folder = place.path().join("run");
        fs::create_dir(&folder).unwrap();
        // Built from the inside out, because no path may be that long.
        let mut inner = folder.join("inner");
        fs::create_dir(&inner).unwrap();
        fs::write(inner.join("file"), "").unwrap();
        for n in 0..20_000 {
            let outer = folder.join(format!("{n}"));
            fs::create_dir(&outer).unwrap();
            fs::write(outer.join("file"), "").unwrap();
            fs::rename(&inner, outer.join("inner")).unwrap();
            inner = outer;
        }
        // One that can't be changed as it is.
        fs::create_dir_all(folder.join("closed/inner")).unwrap();
        fs::write(folder.join("closed/inner/file"), "").unwrap();
        fs::set_permissions(folder.join("closed"), fs::Permissions::from_mode(0o500)).unwrap();
        remove(&folder).unwrap();
        assert!(!folder.exists());
    }
}
