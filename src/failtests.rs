//! Failure tests: lack of space, interrupted download, corrupted Steam files and archives.
//! The main thing checked: the program does not crash and does not damage or delete anything when
//! something goes wrong.

#![cfg(test)]

use std::fs;
use std::path::PathBuf;

/// Own temporary folder per test (removed at the end).
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("vaporust_fail_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
    fn file(&self, name: &str, data: &[u8]) -> PathBuf {
        let p = self.0.join(name);
        if let Some(d) = p.parent() {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(&p, data).unwrap();
        p
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const ACF: &str = "\"AppState\"\n{\n\t\"appid\"\t\t\"70\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"Half-Life\"\n\
\t\"SizeOnDisk\"\t\t\"1000\"\n\t\"buildid\"\t\t\"42\"\n\t\"InstalledDepots\"\n\t{\n\t\t\"1\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"111\"\n\
\t\t\t\"size\"\t\t\"900\"\n\t\t}\n\t}\n\t\"UserConfig\"\n\t{\n\t\t\"language\"\t\t\"english\"\n\t}\n}\n";

/// All kinds of garbage instead of a file.
fn junk_variants() -> Vec<Vec<u8>> {
    let mut v: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"\0\0\0\0".to_vec(),
        vec![0xff, 0xfe, 0x00, 0xd8],
        b"{{{{{{{{".to_vec(),
        b"}}}}}}}}".to_vec(),
        b"\"AppState\"\n{\n\t\"appid\"".to_vec(),
        "\u{feff}\"AppState\"\n{\n\t\"StateFlags\"\t\t\"не число\"\n}\n".as_bytes().to_vec(),
    ];
    // A real file truncated in the middle (the write was interrupted).
    for n in 1..8 {
        v.push(ACF.as_bytes()[..ACF.len() * n / 8].to_vec());
    }
    v
}

#[test]
fn not_enough_space() {
    const GB: u64 = 1 << 30;
    // 10 GB game, 5 free - refused with a clear message.
    let e = crate::net::space_error(10 * GB, 0, Some(5 * GB)).expect("must be refused");
    assert!(e.contains("Не хватает места") && e.contains("10.00 ГБ") && e.contains("5.00 ГБ"), "{e}");
    // Resuming: 8 GB already downloaded, 2 more needed - enough.
    assert!(crate::net::space_error(10 * GB, 8 * GB, Some(5 * GB)).is_none());
    // Exactly enough - fine; free space could not be determined - do not block.
    assert!(crate::net::space_error(5 * GB, 0, Some(5 * GB)).is_none());
    assert!(crate::net::space_error(10 * GB, 0, None).is_none());
    // Downloaded more than the game size (an update made it smaller) - not an overflow.
    assert!(crate::net::space_error(GB, 3 * GB, Some(0)).is_none());
}

#[test]
fn download_interrupted() {
    use crate::should_resume;
    // Connection lost - resume by ourselves, but no more than 3 times in a row.
    for e in [
        "operation timed out",
        "error sending request: connection reset by peer",
        "Не удалось начать установку: CDN unavailable",
        "dns error: no such host",
        "Нет связи со Steam",
    ] {
        assert!(should_resume(e, false, 0), "{e}");
        assert!(!should_resume(e, false, 3), "{e}: enough after 3 tries");
        assert!(!should_resume(e, true, 0), "{e}: stopped by the user");
    }
    // Not a network error - do not retry (it would loop for nothing).
    for e in [
        "Не хватает места на диске: нужно 10.00 ГБ, свободно 5.00 ГБ.",
        "There is not enough space on the disk. (os error 112)",
        "Access is denied. (os error 5)",
        "Установка отменена. Скачанное сохранено, ее можно продолжить.",
        "app not owned",
    ] {
        assert!(!should_resume(e, false, 0), "{e}");
    }
}

#[test]
fn broken_appmanifest() {
    let t = TempDir::new("acf");
    // No file.
    let missing = t.0.join("appmanifest_1.acf");
    let info = crate::local::read_acf(&missing);
    assert_eq!(info.state_flags, 0);
    assert!(crate::local::acf_top(&missing, "installdir").is_none());
    assert!(crate::local::set_acf_top(&missing, "AutoUpdateBehavior", "1").is_err());
    assert!(!missing.exists(), "writing to a missing file does not create it");
    // Garbage and truncated files: reading does not crash.
    for (i, junk) in junk_variants().into_iter().enumerate() {
        let p = t.file(&format!("appmanifest_{i}.acf"), &junk);
        let _ = crate::local::read_acf(&p);
        let _ = crate::local::installed_depots(&p);
        let _ = crate::local::installed_depot_sizes(&p);
        let _ = crate::local::shared_depots(&p);
        let _ = crate::local::acf_top(&p, "buildid");
        let _ = crate::local::acf_top(&p, "installdir");
    }
    // An intact file is read correctly.
    let p = t.file("appmanifest_70.acf", ACF.as_bytes());
    let info = crate::local::read_acf(&p);
    assert_eq!(info.state_flags, 4);
    assert_eq!(info.size_on_disk, 1000);
    assert_eq!(info.user_language, "english");
    assert_eq!(crate::local::installed_depots(&p).get(&1), Some(&111));
    assert_eq!(crate::local::acf_top(&p, "buildid").as_deref(), Some("42"));
}

#[test]
fn broken_libraryfolders() {
    let t = TempDir::new("libs");
    let steam = t.0.join("Steam");
    for junk in junk_variants() {
        t.file("Steam/steamapps/libraryfolders.vdf", &junk);
        let dirs = crate::local::library_dirs(&steam);
        assert_eq!(dirs.first(), Some(&steam), "the Steam folder itself is always there");
        let _ = crate::local::scan_games(&steam);
    }
}

#[test]
fn broken_localconfig_is_not_overwritten() {
    let t = TempDir::new("localconfig");
    let good = "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\
                \t\t\t\t\t\"70\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"-gl\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n";
    // The file ends before the end of the apps section: the edit refuses and does not touch the file.
    let cut = &good[..good.find("\"70\"").unwrap()];
    let p = t.file("localconfig.vdf", cut.as_bytes());
    let _ = crate::launchopts::read(&p, 70);
    let _ = crate::launchopts::read_last_played(&p);
    assert!(crate::launchopts::write(&p, 70, "-novid").is_err());
    assert_eq!(fs::read_to_string(&p).unwrap(), cut, "a broken file is not rewritten");
    // Garbage - also no crash and no write.
    for junk in junk_variants() {
        let p = t.file("junk.vdf", &junk);
        let _ = crate::launchopts::read(&p, 70);
        let _ = crate::launchopts::read_last_played(&p);
        let r = crate::launchopts::write(&p, 70, "-novid");
        if r.is_err() {
            assert_eq!(fs::read(&p).unwrap(), junk, "on error the file is unchanged");
        }
    }
}

#[test]
fn broken_shortcuts_vdf() {
    use crate::shortcuts::Node;
    let root = vec![(
        "shortcuts".to_string(),
        Node::Map(vec![(
            "0".to_string(),
            Node::Map(vec![
                ("appid".into(), Node::Int(3_000_000_123)),
                ("AppName".into(), Node::Str("Игра".into())),
                ("Exe".into(), Node::Str("\"C:\\Games\\game.exe\"".into())),
            ]),
        )]),
    )];
    let bytes = crate::shortcuts::write(&root);
    assert!(crate::shortcuts::parse(&bytes).is_ok());
    // Any truncated piece is an error, not a crash and not an "empty list" (otherwise when adding
    // a shortcut we would rewrite the file without the old shortcuts).
    for n in 0..bytes.len() {
        assert!(crate::shortcuts::parse(&bytes[..n]).is_err(), "cut to {n} bytes");
    }
    let t = TempDir::new("shortcuts");
    let p = t.file("shortcuts.vdf", &bytes[..bytes.len() / 2]);
    assert!(crate::shortcuts::read(&p).is_err());
    assert!(crate::shortcuts::add(&p, "Новая", "\"C:\\new.exe\"", "").is_err());
    assert_eq!(fs::read(&p).unwrap(), &bytes[..bytes.len() / 2], "a broken file is not rewritten");
}

fn zip_with(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn broken_save_backup() {
    let t = TempDir::new("backup");
    let save = t.file("save/slot1.sav", b"progress");
    // Corrupted archive, archive without a file list, empty file - refused, saves untouched.
    for (name, data) in [
        ("junk.zip", b"not a zip at all".to_vec()),
        ("empty.zip", Vec::new()),
        ("nomanifest.zip", zip_with(&[("slot1.sav", b"old")])),
    ] {
        let z = t.file(name, &data);
        assert!(crate::backup::restore_any(&z).is_err(), "{name}");
        assert_eq!(fs::read(&save).unwrap(), b"progress", "{name}");
    }
    // Backing up a folder without files - a clear refusal, not an empty archive.
    let missing = vec![t.0.join("nothing.sav")];
    assert!(crate::backup::backup_to(&t.0.join("copies"), &missing).is_err());
    // Backup into an inaccessible place (a file instead of a folder) - an error, not silence.
    let blocker = t.file("blocker", b"x");
    assert!(crate::backup::backup_to(&blocker, &[save.clone()]).is_err());
    // Normal backup and restore work.
    let (zip, n) = crate::backup::backup_to(&t.0.join("copies"), &[save.clone()]).unwrap();
    assert_eq!(n, 1);
    fs::write(&save, b"broken").unwrap();
    assert_eq!(crate::backup::restore_any(&zip).unwrap(), 1);
    assert_eq!(fs::read(&save).unwrap(), b"progress");
}

#[test]
fn broken_update_archive() {
    let t = TempDir::new("update");
    let exe = t.file("vaporust.exe", b"current version");
    let me = fs::read(std::env::current_exe().unwrap()).unwrap();
    let other_arch = {
        // The same exe, but marked "32 bit" instead of "64" (or vice versa).
        let mut x = me.clone();
        let pe = u32::from_le_bytes(x[0x3c..0x40].try_into().unwrap()) as usize;
        let m = if cfg!(target_pointer_width = "64") { 0x014cu16 } else { 0x8664u16 };
        x[pe + 4..pe + 6].copy_from_slice(&m.to_le_bytes());
        x
    };
    for (what, data) in [
        ("garbage", b"garbage".to_vec()),
        ("empty", Vec::new()),
        ("no exe", zip_with(&[("README.md", b"hi")])),
        ("not a program", zip_with(&[("vaporust.exe", b"text, not a program")])),
        ("other bitness", zip_with(&[("vaporust.exe", &other_arch)])),
    ] {
        assert!(crate::updater::replace_exe(&exe, &data).is_err(), "{what}");
        assert_eq!(fs::read(&exe).unwrap(), b"current version", "{what}: the program is untouched");
        assert!(!exe.with_extension("exe.old").exists(), "{what}");
    }
    // A real exe of our bitness is installed.
    crate::updater::replace_exe(&exe, &zip_with(&[("Vaporust/vaporust.exe", &me)])).unwrap();
    assert_eq!(fs::read(&exe).unwrap().len(), me.len());
    assert_eq!(fs::read(exe.with_extension("exe.old")).unwrap(), b"current version");
}

#[test]
fn staging_conflict_keeps_files() {
    // A piece of a previous attempt is left in the temporary folder.
    let t = TempDir::new("staging");
    let lib = t.0.clone();
    let acf = "\"AppState\"\n{\n\t\"installdir\"\t\t\"Game\"\n}\n";
    t.file("steamapps/appmanifest_60.acf", acf.as_bytes());
    t.file("steamapps/common/Game/data.bin", b"new");
    let st = crate::local::staging_dir(&lib).join("steamapps");
    fs::create_dir_all(st.join("common").join("Game")).unwrap();
    fs::write(st.join("common").join("Game").join("data.bin"), b"old").unwrap();
    // The piece has no appmanifest - it is moved aside (kept in "old"), the game goes to the temporary folder.
    crate::local::to_staging(&lib, 60).unwrap();
    assert_eq!(fs::read(st.join("common/Game/data.bin")).unwrap(), b"new");
    let kept = fs::read_dir(crate::local::staging_dir(&lib).join("old")).unwrap().flatten().next().unwrap().path();
    assert_eq!(fs::read(kept.join("data.bin")).unwrap(), b"old");
    crate::local::unstage(&lib, 60).unwrap();
    // Again a piece, but now with its appmanifest in the temporary folder: a real copy - refused, nothing lost.
    fs::create_dir_all(st.join("common").join("Game")).unwrap();
    fs::write(st.join("common").join("Game").join("data.bin"), b"old").unwrap();
    fs::write(st.join("appmanifest_60.acf"), acf).unwrap();
    assert!(crate::local::to_staging(&lib, 60).is_err());
    assert_eq!(fs::read(lib.join("steamapps/common/Game/data.bin")).unwrap(), b"new");
    assert!(lib.join("steamapps/appmanifest_60.acf").exists(), "appmanifest is in place");
    // Moving back when the library already has such a folder - also refused without losses.
    assert!(crate::local::unstage(&lib, 60).is_err());
    assert_eq!(fs::read(st.join("common/Game/data.bin")).unwrap(), b"old");
    assert_eq!(fs::read(lib.join("steamapps/common/Game/data.bin")).unwrap(), b"new");
    // No temporary folder at all.
    let empty = TempDir::new("staging_empty");
    assert!(crate::local::unstage(&empty.0, 60).is_err());
}

#[test]
fn restore_is_all_or_nothing() {
    let t = TempDir::new("restore_atomic");
    let a = t.file("save/a.sav", b"A-now");
    let b = t.file("save/b.sav", b"B-now");
    // The list has two files but the archive only the first: nothing is replaced.
    let manifest = format!("0_a.sav\t{}\n1_b.sav\t{}\n", a.display(), b.display());
    let z = t.file(
        "partial.zip",
        &zip_with(&[("files/0_a.sav", b"A-old"), ("vaporust_backup.txt", manifest.as_bytes())]),
    );
    assert!(crate::backup::restore_any(&z).is_err());
    assert_eq!(fs::read(&a).unwrap(), b"A-now", "the first file is untouched");
    assert_eq!(fs::read(&b).unwrap(), b"B-now");
    // A folder in place of the second file (unreadable): refused BEFORE writing, the first is untouched.
    let blocked = t.0.join("save").join("dir.sav");
    fs::create_dir_all(blocked.join("inner")).unwrap();
    let manifest = format!("0_a.sav\t{}\n1_d.sav\t{}\n", a.display(), blocked.display());
    let z = t.file(
        "blocked.zip",
        &zip_with(&[("files/0_a.sav", b"A-old"), ("files/1_d.sav", b"D-old"), ("vaporust_backup.txt", manifest.as_bytes())]),
    );
    let e = crate::backup::restore_any(&z).unwrap_err();
    assert!(e.contains("Ничего не восстановлено"), "{e}");
    assert_eq!(fs::read(&a).unwrap(), b"A-now");
    // Failure writing the second file (read-only): the first is restored as it was.
    let ro = t.file("save/ro.sav", b"RO-now");
    let mut perm = fs::metadata(&ro).unwrap().permissions();
    perm.set_readonly(true);
    fs::set_permissions(&ro, perm.clone()).unwrap();
    let manifest = format!("0_a.sav\t{}\n1_r.sav\t{}\n", a.display(), ro.display());
    let z = t.file(
        "readonly.zip",
        &zip_with(&[("files/0_a.sav", b"A-old"), ("files/1_r.sav", b"RO-old"), ("vaporust_backup.txt", manifest.as_bytes())]),
    );
    let e = crate::backup::restore_any(&z).unwrap_err();
    assert!(e.contains("возвращены как были"), "{e}");
    assert_eq!(fs::read(&a).unwrap(), b"A-now", "the first file is rolled back");
    assert_eq!(fs::read(&ro).unwrap(), b"RO-now");
    let leftovers = fs::read_dir(t.0.join("save")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("vaporust-tmp")).count();
    assert_eq!(leftovers, 0, "no temporary files left");
    // A new file that did not exist before is deleted on rollback.
    let fresh = t.0.join("save").join("new.sav");
    let manifest = format!("0_n.sav\t{}\n1_r.sav\t{}\n", fresh.display(), ro.display());
    let z = t.file(
        "fresh.zip",
        &zip_with(&[("files/0_n.sav", b"N"), ("files/1_r.sav", b"R"), ("vaporust_backup.txt", manifest.as_bytes())]),
    );
    assert!(crate::backup::restore_any(&z).is_err());
    assert!(!fresh.exists());
    #[allow(clippy::permissions_set_readonly_false)]
    perm.set_readonly(false);
    fs::set_permissions(&ro, perm).unwrap();
}

/// QA-01: a file that cannot be read (the game holds it open without shared read) must not
/// be treated as "nonexistent" and deleted on rollback.
#[cfg(windows)]
#[test]
fn restore_keeps_unreadable_file() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = TempDir::new("restore_locked");
    let a = t.file("save/a.sav", b"A-now");
    let b_dir = t.0.join("save").join("b.sav");
    fs::create_dir_all(&b_dir).unwrap();
    let manifest = format!("0_a.sav\t{}\n1_b.sav\t{}\n", a.display(), b_dir.display());
    let z = t.file(
        "locked.zip",
        &zip_with(&[("files/0_a.sav", b"A-old"), ("files/1_b.sav", b"B"), ("vaporust_backup.txt", manifest.as_bytes())]),
    );
    // Reading denied, writing and deleting allowed (FILE_SHARE_WRITE | FILE_SHARE_DELETE).
    let lock = fs::OpenOptions::new().read(true).share_mode(0x2 | 0x4).open(&a).unwrap();
    let e = crate::backup::restore_any(&z).unwrap_err();
    drop(lock);
    assert!(e.contains("Ничего не восстановлено"), "{e}");
    assert_eq!(fs::read(&a).unwrap(), b"A-now", "the file is in place and unchanged");
}

#[test]
fn backups_in_one_second_do_not_overwrite() {
    let t = TempDir::new("backup_names");
    let save = t.file("s.sav", b"first");
    let dir = t.0.join("copies");
    let (z1, _) = crate::backup::backup_to(&dir, &[save.clone()]).unwrap();
    fs::write(&save, b"second").unwrap();
    let (z2, _) = crate::backup::backup_to(&dir, &[save.clone()]).unwrap();
    fs::write(&save, b"third").unwrap();
    let (z3, _) = crate::backup::backup_to(&dir, &[save.clone()]).unwrap();
    assert!(z1 != z2 && z2 != z3 && z1 != z3, "{z1:?} {z2:?} {z3:?}");
    crate::backup::restore_any(&z1).unwrap();
    assert_eq!(fs::read(&save).unwrap(), b"first", "the first copy is not overwritten by the second");
    crate::backup::restore_any(&z2).unwrap();
    assert_eq!(fs::read(&save).unwrap(), b"second");
}

/// A read-only file (for example an appmanifest protected by the user): the change fails with
/// an error, the file stays exactly as it was and no temporary file is left behind.
#[test]
fn read_only_file_is_not_damaged() {
    let t = TempDir::new("readonly");
    let acf = t.file("appmanifest_70.acf", ACF.as_bytes());
    let mut perm = fs::metadata(&acf).unwrap().permissions();
    perm.set_readonly(true);
    fs::set_permissions(&acf, perm.clone()).unwrap();
    let res = crate::local::set_user_config(&acf, "language", "russian");
    let res2 = crate::util::write_atomic(&acf, b"new");
    perm.set_readonly(false);
    fs::set_permissions(&acf, perm).unwrap();
    assert!(res.is_err() || fs::read_to_string(&acf).unwrap().contains("russian"), "a success must really change the file");
    assert!(res2.is_err(), "replacing a read-only file must fail");
    if res.is_err() {
        assert_eq!(fs::read_to_string(&acf).unwrap(), ACF);
    }
    let left: Vec<_> = fs::read_dir(&t.0).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("vaporust-tmp")).collect();
    assert!(left.is_empty(), "temporary files left: {left:?}");
}

/// Update rollback: the failed version goes aside, the previous one is back in place; when the
/// previous one is missing, nothing changes.
#[test]
fn update_rollback() {
    let t = TempDir::new("rollback");
    let exe = t.file("vaporust.exe", b"new version");
    let old = t.file("vaporust.exe.old", b"old version");
    crate::updater::rollback(&exe, &old).unwrap();
    assert_eq!(fs::read(&exe).unwrap(), b"old version");
    assert_eq!(fs::read(exe.with_extension("exe.failed")).unwrap(), b"new version");
    assert!(!old.exists());
    // No previous version: the exe stays where it is.
    assert!(crate::updater::rollback(&exe, &old).is_err());
    assert_eq!(fs::read(&exe).unwrap(), b"old version");
}
