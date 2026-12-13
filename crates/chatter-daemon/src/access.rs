use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

use chatter_client::settings::invalid;
use exacl::{AclEntry, AclEntryKind, Perm};
use nix::unistd::{geteuid, User};

use crate::{
    device::{is_event_name, Device},
    enrollment::Enrollment,
};

const ACCOUNT: &str = "chatter";
const LOCK_PATH: &str = "/run/lock/chatter-device-access";
pub const ENROLLMENT_PATH: &str = "/etc/chatter/devices.toml";
const UINPUT_PATH: &str = "/dev/uinput";
const UINPUT_SYSFS: &str = "/sys/class/misc/uinput";
const INPUT_PATH: &str = "/dev/input";
const INPUT_SYSFS: &str = "/sys/class/input";

#[derive(clap::Subcommand)]
pub enum Command {
    /// Apply enrollment to one kernel device as it appears or changes.
    Update { kernel_name: String },
    /// Disable new grants and remove the dedicated account's current ACL entries.
    RevokeAll,
    /// Re-enable grants after the package is installed again.
    Enable,
}

pub fn run(command: Command) -> io::Result<()> {
    if !geteuid().is_root() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "device ACLs require root",
        ));
    }
    let mut lock = access_lock(Path::new(LOCK_PATH))?;
    match command {
        Command::Enable => return lock.set_len(0),
        Command::RevokeAll => lock.write_all(b"disabled\n")?,
        Command::Update { .. } if lock.metadata()?.len() > 0 => return Ok(()),
        Command::Update { .. } => {}
    }
    let Some(user) = User::from_name(ACCOUNT)? else {
        return match command {
            Command::RevokeAll => Ok(()),
            _ => Err(io::Error::new(
                io::ErrorKind::NotFound,
                "chatter service account is missing",
            )),
        };
    };
    if user.uid.is_root() {
        return Err(invalid(
            "chatter must be a dedicated non-root service account",
        ));
    }
    let uid = user.uid.as_raw();
    match command {
        Command::Update { kernel_name } if kernel_name == "uinput" => apply_node(
            Path::new(UINPUT_PATH),
            Path::new(UINPUT_SYSFS),
            uid,
            Perm::READ | Perm::WRITE,
        ),
        Command::Update { kernel_name } if is_event_name(&kernel_name) => {
            update_event(&kernel_name, uid)
        }
        Command::Update { .. } => Err(invalid("expected uinput or eventN")),
        Command::RevokeAll => revoke_all(uid),
        Command::Enable => unreachable!(),
    }
}

fn access_lock(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)?;
    file.lock()?;
    Ok(file)
}

fn update_event(name: &str, uid: libc::uid_t) -> io::Result<()> {
    let path = Path::new(INPUT_PATH).join(name);
    let sysfs = Path::new(INPUT_SYSFS).join(name);
    let Some(file) = pin_node(&path, &sysfs)? else {
        return Ok(());
    };
    match event_selection(name) {
        Ok(Some(duplicates)) => {
            if duplicates.is_empty() {
                set_acl(&file, uid, Perm::READ)
            } else {
                set_acl(&file, uid, Perm::empty())?;
                for device in duplicates {
                    if let Some(name) = device.file_name() {
                        apply_node(
                            &device,
                            &Path::new(INPUT_SYSFS).join(name),
                            uid,
                            Perm::empty(),
                        )?;
                    }
                }
                Err(invalid(
                    "ambiguous device enrollment; no matching nodes were granted access",
                ))
            }
        }
        Ok(None) => set_acl(&file, uid, Perm::empty()),
        Err(error) => {
            set_acl(&file, uid, Perm::empty())?;
            Err(error)
        }
    }
}

fn event_selection(name: &str) -> io::Result<Option<Vec<PathBuf>>> {
    let Some(device) = missing_is_none(Device::read_event(name))?.flatten() else {
        return Ok(None);
    };
    let Some(enrollment) = missing_is_none(Enrollment::load(Path::new(ENROLLMENT_PATH)))? else {
        return Ok(None);
    };
    if enrollment.automatic(&device) {
        return Ok(Some(Vec::new()));
    }
    let Some(selector) = enrollment
        .devices
        .iter()
        .find(|selector| selector.matches(&device))
    else {
        return Ok(None);
    };
    let duplicates = Device::list()?
        .into_iter()
        .filter(|candidate| candidate.path != device.path && selector.matches(candidate))
        .map(|candidate| candidate.path)
        .collect();
    Ok(Some(duplicates))
}

fn revoke_all(uid: libc::uid_t) -> io::Result<()> {
    let mut result = apply_node(
        Path::new(UINPUT_PATH),
        Path::new(UINPUT_SYSFS),
        uid,
        Perm::empty(),
    );
    if let Some(entries) = missing_is_none(fs::read_dir(INPUT_PATH))? {
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            if name.to_str().is_some_and(is_event_name) {
                let revoked = apply_node(
                    &entry.path(),
                    &Path::new(INPUT_SYSFS).join(name),
                    uid,
                    Perm::empty(),
                );
                result = result.and(revoked);
            }
        }
    }
    result
}

fn apply_node(path: &Path, sysfs: &Path, uid: libc::uid_t, permissions: Perm) -> io::Result<()> {
    if let Some(file) = pin_node(path, sysfs)? {
        set_acl(&file, uid, permissions)?;
    }
    Ok(())
}

fn pin_node(path: &Path, sysfs: &Path) -> io::Result<Option<File>> {
    // O_PATH pins the inode without opening the character device.
    let Some(file) = missing_is_none(
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
            .open(path),
    )?
    else {
        return Ok(None);
    };
    let metadata = file.metadata()?;
    if !metadata.file_type().is_char_device() || metadata.uid() != 0 {
        return Err(invalid(format!(
            "{} is not a root-owned character device",
            path.display()
        )));
    }
    let Some(device) = missing_is_none(fs::read_to_string(sysfs.join("dev")))? else {
        return Ok(None);
    };
    let number = metadata.rdev();
    let expected = format!("{}:{}", libc::major(number), libc::minor(number));
    if device.trim_end() != expected {
        return Err(invalid(format!(
            "device number changed for {}",
            path.display()
        )));
    }
    Ok(Some(file))
}

fn missing_is_none<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn set_acl(file: &File, uid: libc::uid_t, permissions: Perm) -> io::Result<()> {
    let pinned = format!("/proc/self/fd/{}", file.as_raw_fd());
    let old = exacl::getfacl(&pinned, None)?;
    let new = update_acl(&old, uid, permissions);
    if new != old {
        exacl::setfacl(&[pinned], &new, None)?;
    }
    Ok(())
}

fn update_acl(old: &[AclEntry], uid: libc::uid_t, permissions: Perm) -> Vec<AclEntry> {
    use AclEntryKind::{Group, Mask, User};

    let numeric = uid.to_string();
    let mut entries = old.to_vec();
    let ours =
        |entry: &AclEntry| entry.kind == User && (entry.name == ACCOUNT || entry.name == numeric);
    let old_mask = entries
        .iter()
        .find(|entry| entry.kind == Mask)
        .map(|entry| entry.perms);
    match entries.iter().find(|entry| ours(entry)) {
        None if permissions.is_empty() => return entries,
        Some(entry)
            if entry.perms == permissions
                && old_mask.is_some_and(|mask| mask.contains(permissions)) =>
        {
            return entries;
        }
        _ => {}
    }
    entries.retain(|entry| !ours(entry));

    if permissions.is_empty() {
        let has_named = entries
            .iter()
            .any(|entry| matches!(entry.kind, User | Group) && !entry.name.is_empty());
        if !has_named {
            entries.retain(|entry| entry.kind != Mask);
            if let Some(mask) = old_mask {
                for entry in entries.iter_mut().filter(|entry| entry.kind == Group) {
                    entry.perms &= mask;
                }
            }
        }
        return entries;
    }

    let prior = old_mask.unwrap_or_else(|| {
        entries
            .iter()
            .find(|entry| entry.kind == Group && entry.name.is_empty())
            .map_or(Perm::empty(), |entry| entry.perms)
    });
    let newly_unmasked = permissions - prior;
    for entry in &mut entries {
        if entry.kind == Group || (entry.kind == User && !entry.name.is_empty()) {
            // Widening the mask must leave existing entries' effective permissions intact.
            entry.perms -= newly_unmasked;
        }
    }
    entries.retain(|entry| entry.kind != Mask);
    entries.push(AclEntry::allow_user(&numeric, permissions, None));
    entries.push(AclEntry::allow_mask(prior | permissions, None));
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn pinned_acl_grant_and_revoke_leave_base_mode_intact() {
        let file = tempfile::tempfile().unwrap();
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .unwrap();
        let uid = geteuid().as_raw() ^ 1;
        let perms = Perm::READ | Perm::WRITE;
        let pinned = format!("/proc/self/fd/{}", file.as_raw_fd());
        let before = exacl::getfacl(&pinned, None).unwrap();
        set_acl(&file, uid, perms).unwrap();
        let granted = exacl::getfacl(&pinned, None).unwrap();
        assert_eq!(granted.len(), before.len() + 2);
        assert!(granted
            .iter()
            .any(|entry| entry.kind == AclEntryKind::Mask && entry.perms == perms));
        set_acl(&file, uid, Perm::empty()).unwrap();
        assert_eq!(exacl::getfacl(&pinned, None).unwrap(), before);
        assert_eq!(file.metadata().unwrap().mode() & 0o777, 0o600);
    }

    #[test]
    fn widening_mask_keeps_other_users_and_groups_read_only() {
        let mut old = exacl::from_mode(0o660);
        old.push(AclEntry::allow_user("2001", Perm::READ | Perm::WRITE, None));
        old.push(AclEntry::allow_mask(Perm::READ, None));
        let result = update_acl(&old, 2002, Perm::READ | Perm::WRITE);
        assert!(result
            .iter()
            .filter(|entry| { entry.kind == AclEntryKind::Group || entry.name == "2001" })
            .all(|entry| entry.perms == Perm::READ));
        let revoked = update_acl(&result, 2002, Perm::empty());
        assert!(revoked
            .iter()
            .any(|entry| entry.name == "2001" && entry.perms == Perm::READ));
        assert!(revoked.iter().all(|entry| entry.name != "2002"));
    }
}
