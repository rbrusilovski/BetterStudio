//! Windows: a less privileged AppContainer, each run in one of its own (decision 0020 rule 4).
//!
//! This half is the daemon's. For each run it makes the AppContainer's profile, opens the run's folder to
//! it, has [`starter`] start Blender in it, and takes the profile away again.
//!
//! **Blender is started by a process of its own**, this program run once more ([`start_if_asked`]). To make
//! a desktop in another window station, a process has to move there as a whole. In the daemon that would
//! take along whatever else it starts at that moment. The job that holds the starter holds Blender too, and
//! whatever the starter has made goes with it.
//!
//! **What a killed daemon leaves** is the profile. The next run deletes it: a profile is in use only as long
//! as the mutex with its name is there, and Windows takes that away with the daemon.
//!
//! Each block of `unsafe` code says why it is sound.

use std::ffi::OsStr;
use std::fs;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, LocalFree, STATUS_ACCESS_DENIED, STATUS_DLL_INIT_FAILED,
    STATUS_DLL_NOT_FOUND,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, EXPLICIT_ACCESS_W, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    SE_OBJECT_TYPE, SE_REGISTRY_KEY, SET_ACCESS, SetEntriesInAclW, SetNamedSecurityInfoW,
    TRUSTEE_IS_SID, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, GetAppContainerFolderPath,
};
use windows_sys::Win32::Security::{
    CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, FreeSid, OBJECT_INHERIT_ACE, PSID,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Registry::KEY_READ;
use windows_sys::Win32::System::Threading::CreateMutexW;

use super::super::folder;
use super::super::private_folder;
use super::{Holder, NotStarted};
#[cfg(not(feature = "test-support"))]
use crate::process::this_program as starter_program;
use crate::process::{Ended, Finished, Limits, Stop, run_until};

#[path = "windows_starter.rs"]
mod starter;

#[cfg(feature = "test-support")]
pub use for_tests::start_with;
#[cfg(feature = "test-support")]
use for_tests::starter_program;
pub use starter::start_if_asked;

/// What the name of each profile starts with. All in small letters, as Windows writes its folder.
const PROFILE: &str = "betterstudio.blender.";

/// Where Windows keeps each profile's keys, the way `SetNamedSecurityInfoW` names them.
const KEYS: &str = r"CURRENT_USER\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer\Storage\";

const TRY_AGAIN: &str = "Try again; if it stays like this, tell the person: BetterStudio may need a fix \
                         for this computer";

/// What holds Blender on Windows.
pub(super) fn holder() -> Option<&'static dyn Holder> {
    Some(&AppContainer)
}

#[derive(Debug)]
struct AppContainer;

impl Holder for AppContainer {
    fn run(
        &self,
        command: Command,
        folder: &Path,
        limits: Limits,
        stop: &Stop,
    ) -> Result<Finished, NotStarted> {
        let couldnt = |what: &str| {
            let what = what.to_string();
            move |err: io::Error| not_started(format!("{what}: {err}"), TRY_AGAIN)
        };
        let profile = Profile::new().map_err(couldnt("Windows made no profile for it"))?;
        profile.clear_what_others_left();
        allow(
            SE_FILE_OBJECT,
            folder.as_os_str(),
            profile.sid.0,
            READ_AND_WRITE,
        )
        .map_err(couldnt("Blender's folder couldn't be opened to it"))?;
        // Out of Blender's reach, so what it says there is the starter's own word.
        let says = private_folder().map_err(couldnt("it got no folder for its word"))?;
        let word = says.path().join("word");

        let mut starts =
            Command::new(starter_program().map_err(couldnt("BetterStudio's program isn't there"))?);
        starts
            .arg(starter::START)
            .arg(&profile.name)
            .arg(&word)
            .arg(command.get_current_dir().unwrap_or(folder))
            .arg(command.get_program())
            .args(command.get_args());
        for (name, value) in command.get_envs() {
            match value {
                Some(value) => starts.env(name, value),
                None => starts.env_remove(name),
            };
        }
        let finished = run_until(starts, limits, stop).map_err(couldnt(
            "BetterStudio's program that starts it didn't start",
        ))?;
        let word = fs::read_to_string(word).unwrap_or_default();
        match word.as_str() {
            starter::STARTED => match why_it_never_ran(&finished) {
                Some((why, fix)) => Err(not_started(why.into(), fix)),
                None => Ok(finished),
            },
            // Its time was up, or it was stopped, before it came that far.
            "" if !matches!(finished.ended, Ended::Exited(_)) => Ok(finished),
            "" => Err(not_started(
                "BetterStudio's program that starts it broke down".into(),
                "If BetterStudio was just updated, restart its daemon: `betterstudio daemon stop`",
            )),
            why => Err(not_started(why.into(), TRY_AGAIN)),
        }
    }
}

fn not_started(why: String, fix: &str) -> NotStarted {
    NotStarted::Sandbox {
        why,
        fix: fix.into(),
    }
}

/// Why Windows ended Blender before its first instruction, and what to do. A Blender that ran has printed
/// its version, which it can't take back, so a file can't have this said.
fn why_it_never_ran(finished: &Finished) -> Option<(&'static str, &'static str)> {
    let Ended::Exited(status) = finished.ended else {
        return None;
    };
    if !finished.stdout.is_empty() {
        return None;
    }
    match status.code()? {
        STATUS_DLL_NOT_FOUND | STATUS_ACCESS_DENIED => Some((
            "in it, Windows keeps Blender from its own program files, as it does for most folders outside \
             Program Files",
            "Ask the person to install Blender 5.2 or later from https://www.blender.org in the usual place, \
             C:\\Program Files\\Blender Foundation, and, if they had chosen another one, to run \
             `betterstudio blender use <program>` with the new one in a terminal",
        )),
        STATUS_DLL_INIT_FAILED => Some((
            "Windows gave Blender no place for its windows there. Another program, such as a browser, may \
             hold that place and keep it closed",
            "Ask the person to close their other programs, or to sign out of Windows and in again, and then \
             try again",
        )),
        _ => None,
    }
}

/// To read in a folder.
const READ: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;
/// The same, and write and delete, but not change who may.
const READ_AND_WRITE: u32 = READ | FILE_GENERIC_WRITE | DELETE;

/// Gives the AppContainer `sid` these rights in a folder, or a key of the registry, and all that will be in it,
/// and no others.
fn allow(kind: SE_OBJECT_TYPE, place: &OsStr, sid: PSID, rights: u32) -> io::Result<()> {
    let place = wide(place);
    let access = EXPLICIT_ACCESS_W {
        grfAccessPermissions: rights,
        grfAccessMode: SET_ACCESS,
        grfInheritance: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
        Trustee: TRUSTEE_W {
            TrusteeForm: TRUSTEE_IS_SID,
            ptstrName: sid.cast(),
            ..Default::default()
        },
    };
    let (mut old, mut new, mut descriptor) = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    let worked = |code| match code {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    };
    // SAFETY: the name ends in a zero, `access` names a valid SID, and the other pointers are places for
    // the results. `old` is part of `descriptor`. That and `new` are freed once, after their last use; a
    // null is allowed there.
    unsafe {
        let done = worked(GetNamedSecurityInfoW(
            place.as_ptr(),
            kind,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut old,
            ptr::null_mut(),
            &mut descriptor,
        ))
        .and_then(|()| worked(SetEntriesInAclW(1, &access, old, &mut new)))
        .and_then(|()| {
            worked(SetNamedSecurityInfoW(
                place.as_ptr(),
                kind,
                DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                new,
                ptr::null(),
            ))
        });
        LocalFree(new.cast());
        LocalFree(descriptor);
        done
    }
}

/// An AppContainer's profile: a folder in the person's AppData, where Blender has its temporary folder,
/// and some keys in their registry. Windows starts nothing in an AppContainer without one. It goes when this
/// is dropped.
struct Profile {
    name: String,
    sid: Sid,
    /// The folder that holds the folders of all profiles.
    all: PathBuf,
    /// Its name is the profile's. While it is there, the profile is in use.
    _in_use: OwnedHandle,
}

impl Profile {
    fn new() -> io::Result<Self> {
        let number = RandomState::new().build_hasher().finish();
        let name = format!("{PROFILE}{number:016x}");
        // First of all, so that nobody finds the profile without it.
        let in_use = claim(&name)?.ok_or_else(|| io::Error::other("its name is taken"))?;
        let wide_name = wide(&name);
        let mut sid = Sid(ptr::null_mut());
        // SAFETY: the name ends in a zero, no capability is named, and `sid` is a place for the result.
        worked(unsafe {
            let name = wide_name.as_ptr();
            CreateAppContainerProfile(name, name, name, ptr::null(), 0, &mut sid.0)
        })?;
        let all = folder_of_all(sid.0).inspect_err(|_| {
            // Blender never ran in it, so there is nothing in its folder to look out for.
            // SAFETY: the name ends in a zero.
            unsafe { DeleteAppContainerProfile(wide_name.as_ptr()) };
        })?;
        let new = Self {
            name,
            sid,
            all,
            _in_use: in_use,
        };
        new.only_to_read(&new.all.join(&new.name))?;
        new.only_to_read_keys()?;
        Ok(new)
    }

    /// Lets Blender only read in the profile's folder, before it runs. It could make a folder there that nobody may
    /// look into, its owner included, and then BetterStudio couldn't delete that. Blender works without.
    fn only_to_read(&self, folder: &Path) -> io::Result<()> {
        allow(SE_FILE_OBJECT, folder.as_os_str(), self.sid.0, READ)?;
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                self.only_to_read(&entry.path())?;
            }
        }
        Ok(())
    }

    /// The same with the keys that Windows made for it in the person's part of the registry.
    fn only_to_read_keys(&self) -> io::Result<()> {
        let its_own = format!("{KEYS}{}", self.name);
        let read = |key: &str| allow(SE_REGISTRY_KEY, key.as_ref(), self.sid.0, KEY_READ);
        read(&its_own)?;
        // For AppContainers within this one. Nothing says that every Windows makes it.
        match read(&format!(r"{its_own}\Children")) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            done => done,
        }
    }

    /// Deletes the profiles that daemons left when they were killed. What can't be deleted now is tried again
    /// by the next run.
    fn clear_what_others_left(&self) {
        for entry in fs::read_dir(&self.all).into_iter().flatten().flatten() {
            let name = entry.file_name();
            if let Some(name) = name.to_str()
                && name.starts_with(PROFILE)
                && let Ok(Some(_claimed)) = claim(name)
                // Another run may have cleared it since the folder was read.
                && fs::symlink_metadata(entry.path()).is_ok()
            {
                let _ = delete(&self.all, name);
            }
        }
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        // Something such as a virus scanner may still look at a file.
        for _ in 0..10 {
            if delete(&self.all, &self.name).is_ok() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Deletes a profile. Whatever ran in it may have left links in its folder, or a link in its place, so the
/// folder goes first, in a way that follows none. An empty one takes its place at once: it is by the folder that
/// the next run finds a profile that is still there. If anything in it can't be deleted, the profile stays.
fn delete(all: &Path, name: &str) -> io::Result<()> {
    let its_own = all.join(name);
    match folder::remove(&its_own) {
        // A try before this one came that far.
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        done => done?,
    }
    fs::create_dir(its_own)?;
    // SAFETY: the name ends in a zero.
    worked(unsafe { DeleteAppContainerProfile(wide(name).as_ptr()) })
}

fn folder_of_all(sid: PSID) -> io::Result<PathBuf> {
    let (mut text, mut path) = (ptr::null_mut(), ptr::null_mut());
    // SAFETY: `sid` is a valid SID. Windows gives texts that end in a zero. Both are copied, and freed once.
    let its_own = unsafe {
        if ConvertSidToStringSidW(sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let found = worked(GetAppContainerFolderPath(text, &mut path));
        LocalFree(text.cast());
        found?;
        let its_own = PathBuf::from(text_at(path));
        CoTaskMemFree(path.cast());
        its_own
    };
    // `Packages\<name>\AC`
    let all = its_own.ancestors().nth(2);
    all.map(Path::to_path_buf)
        .ok_or_else(|| io::Error::other("its folder is in an odd place"))
}

fn mutex_name(profile: &str) -> Vec<u16> {
    // For all sign-ins of the person: they share the folder of the profiles.
    wide(format!(r"Global\{profile}"))
}

/// Takes a profile's name, for as long as what this gives is there. `None` if its daemon, or another one that
/// clears it, has it.
fn claim(profile: &str) -> io::Result<Option<OwnedHandle>> {
    // SAFETY: the name ends in a zero. What comes back is a new handle that nothing else owns.
    unsafe {
        let made = CreateMutexW(ptr::null(), 0, mutex_name(profile).as_ptr());
        let was_there = GetLastError() == ERROR_ALREADY_EXISTS;
        if made.is_null() {
            return Err(io::Error::last_os_error());
        }
        let made = OwnedHandle::from_raw_handle(made);
        Ok((!was_there).then_some(made))
    }
}

/// A SID that Windows made, freed once.
struct Sid(PSID);

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: nothing else frees it. `Sid` starts out as a null, which isn't freed.
        unsafe {
            if !self.0.is_null() {
                FreeSid(self.0);
            }
        }
    }
}

fn worked(result: windows_sys::core::HRESULT) -> io::Result<()> {
    if result < 0 {
        return Err(io::Error::from_raw_os_error(result));
    }
    Ok(())
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// # Safety
/// `text` has to be a text that ends in a zero.
unsafe fn text_at(text: *const u16) -> std::ffi::OsString {
    // SAFETY: as the caller says, it can be read up to the zero.
    let units = unsafe {
        let length = (0..).take_while(|n| *text.add(*n) != 0).count();
        std::slice::from_raw_parts(text, length)
    };
    std::os::windows::ffi::OsStringExt::from_wide(units)
}

#[cfg(feature = "test-support")]
mod for_tests {
    use std::io;
    use std::path::PathBuf;
    use std::sync::OnceLock;

    static PROGRAM: OnceLock<PathBuf> = OnceLock::new();

    /// Test-only: has this program start Blender, because a test's own can't. The first one stays.
    pub fn start_with(program: PathBuf) {
        let _ = PROGRAM.set(program);
    }

    pub(super) fn starter_program() -> io::Result<PathBuf> {
        PROGRAM
            .get()
            .cloned()
            .map_or_else(crate::process::this_program, Ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Blender can't write there, but what else might be left there mustn't keep the profile from going.
    #[test]
    fn a_profile_goes_with_whatever_is_in_it() {
        let profile = Profile::new().unwrap();
        let folder = profile.all.join(&profile.name);
        fs::write(folder.join("left"), "x").unwrap();
        fs::write(folder.join("locked"), "x").unwrap();
        let mut locked = fs::metadata(folder.join("locked")).unwrap().permissions();
        locked.set_readonly(true);
        fs::set_permissions(folder.join("locked"), locked).unwrap();
        // Windows takes these names only like this.
        let plain = PathBuf::from(format!(r"\\?\{}", folder.display()));
        fs::write(plain.join("file."), "x").unwrap();
        for name in ["folder.", "folder "] {
            fs::create_dir(plain.join(name)).unwrap();
            fs::write(plain.join(name).join("inside"), "x").unwrap();
        }
        drop(profile);
        assert!(!folder.exists());
    }
}
