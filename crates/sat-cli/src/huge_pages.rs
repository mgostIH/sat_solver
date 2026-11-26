//! Transparent huge pages for the solver's memory, through glibc.
//!
//! glibc's `malloc` advises the kernel to back its memory with transparent huge pages when
//! the process starts with `GLIBC_TUNABLES=glibc.malloc.hugetlb=1` (glibc 2.35 and later; the
//! kernel must allow it, `/sys/kernel/mm/transparent_hugepage/enabled` at `madvise` or
//! `always`). The search is unchanged and large instances take 6% to 7% less wall time
//! (`docs/experiments/2026-11-26-spectral-uses.md`, section M). Tunables are read when the C
//! library starts, so a process cannot switch them on for itself: [`restart`] executes the
//! program again with the variable set.
//!
//! How glibc 2.44 reads the variable, checked against the library: entries are separated by
//! colons and read from left to right, so the last assignment of a tunable counts; unknown
//! names are skipped, and so is an entry without `=` that a colon follows; the whole variable
//! is ignored if the last entry has no `=` (a trailing colon makes an empty last entry) or
//! if any entry has a second `=`. Older versions differ in what they ignore.

/// The tunable's name in `GLIBC_TUNABLES`.
const TUNABLE: &str = "glibc.malloc.hugetlb";

/// Carries the process id through the restart, so that a restart never repeats whatever
/// becomes of `GLIBC_TUNABLES` (the loader removes it from the environment of a set-id
/// program). The id stays the same across `exec` and differs in every other process.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const RESTARTED: &str = "SAT_SOLVER_RESTARTED";

/// Whether glibc ignores this value of `GLIBC_TUNABLES` as a whole.
fn rejected(tunables: &str) -> bool {
    if tunables.is_empty() {
        return false;
    }
    let mut last_assigns = false;
    for item in tunables.split(':') {
        let signs = item.matches('=').count();
        if signs > 1 {
            return true;
        }
        last_assigns = signs == 1;
    }
    !last_assigns
}

/// The value glibc takes for the huge-page tunable from `tunables`, if any.
fn assignment(tunables: &str) -> Option<&str> {
    if rejected(tunables) {
        return None;
    }
    let mut value = None;
    for item in tunables.split(':') {
        if let Some((name, assigned)) = item.split_once('=')
            && name == TUNABLE
        {
            value = Some(assigned);
        }
    }
    value
}

/// The number a tunable's value stands for: decimal, `0x` hexadecimal or `0` octal after
/// optional blanks and a plus sign, as glibc reads it.
fn number(value: &str) -> Option<u64> {
    let value = value.trim_start_matches([' ', '\t']);
    let value = value.strip_prefix('+').unwrap_or(value);
    if value.starts_with(['+', '-']) {
        return None;
    }
    let (digits, radix) = if let Some(digits) = value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
        (digits, 16)
    } else if value.len() > 1 && value.starts_with('0') {
        (&value[1..], 8)
    } else {
        (value, 10)
    };
    if digits.starts_with(['+', '-']) {
        return None;
    }
    u64::from_str_radix(digits, radix).ok()
}

/// `tunables`, which glibc must not reject, with the huge-page tunable set to `value` and
/// every other entry kept.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn with_assignment(tunables: &str, value: &str) -> String {
    let mut items = Vec::new();
    for item in tunables.split(':') {
        let ours = item.split_once('=').is_some_and(|(name, _)| name == TUNABLE);
        if !item.is_empty() && !ours {
            items.push(item.to_owned());
        }
    }
    items.push(format!("{TUNABLE}={value}"));
    items.join(":")
}

/// Whether this code is mapped from the file that `/proc/self/exe` names. It is not when the
/// program was started through the dynamic loader (`ld-linux.so sat-solver ...`):
/// `/proc/self/exe` is then the loader, and executing it again would run the loader on the
/// solver's arguments.
///
/// The two names are compared as the kernel prints them. Device numbers would not do (on
/// btrfs the one in `/proc/self/maps` differs from the one `stat` reports); a file name with
/// a line break is printed differently in the two places and counts as not the same, which
/// only costs the restart.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn started_directly() -> bool {
    use std::os::unix::ffi::OsStrExt;

    let Ok(executable) = std::fs::read_link("/proc/self/exe") else {
        return false;
    };
    // Names the two files print differently, or that could be another file's name, are not
    // compared: `/proc/self/maps` writes a line break as `\012`, and both mark a removed
    // file by appending ` (deleted)`.
    let name = executable.as_os_str().as_bytes();
    if name.contains(&b'\n') || name.contains(&b'\\') || name.ends_with(b" (deleted)") {
        return false;
    }
    let Ok(maps) = std::fs::read("/proc/self/maps") else {
        return false;
    };
    let address = started_directly as fn() -> bool as usize;
    for line in maps.split(|&byte| byte == b'\n') {
        // `start-end perms offset device inode      path`
        let mut fields = line.splitn(6, |&byte| byte == b' ');
        let Some(range) = fields.next().and_then(|field| std::str::from_utf8(field).ok()) else {
            continue;
        };
        let Some((start, end)) = range.split_once('-') else {
            continue;
        };
        let (Ok(start), Ok(end)) = (usize::from_str_radix(start, 16), usize::from_str_radix(end, 16)) else {
            continue;
        };
        if !(start..end).contains(&address) {
            continue;
        }
        let Some(path) = fields.nth(4) else {
            return false;
        };
        return path.trim_ascii_start() == executable.as_os_str().as_bytes();
    }
    false
}

/// Executes the program again with the huge-page tunable at 1, or at 0 if `disable`, unless
/// the environment already has it so: by default any assignment of the tunable is kept, and
/// `disable` keeps only a 0.
///
/// Returns if nothing has to change, if this process is the restarted one, if
/// `GLIBC_TUNABLES` is not text or glibc rejects it (appending to it could switch on entries
/// glibc was ignoring), or if the running program cannot be executed again as it is; the
/// solver then runs in the environment it has. Call it before reading input or opening
/// output files.
///
/// The running image itself is executed, through a descriptor, so a binary replaced on disk
/// since the start is not picked up (after its removal there is no restart: its name can no
/// longer be told from another file's). A tool that does not follow `exec` (valgrind
/// without `--trace-children=yes`) loses the process at a restart: assign the tunable in the
/// environment to keep it attached.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn restart(disable: bool) {
    use std::ffi::{CString, c_char};
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStringExt;

    let marker = std::process::id().to_string();
    if std::env::var(RESTARTED).is_ok_and(|value| value == marker) {
        return;
    }
    let tunables = match std::env::var("GLIBC_TUNABLES") {
        Ok(tunables) => tunables,
        Err(std::env::VarError::NotPresent) => String::new(),
        Err(std::env::VarError::NotUnicode(_)) => return,
    };
    if rejected(&tunables) {
        return;
    }
    let value = match (disable, assignment(&tunables)) {
        (false, None) => "1",
        (true, current) if current.and_then(number) != Some(0) => "0",
        _ => return,
    };
    let Ok(image) = std::fs::File::open("/proc/self/exe") else {
        return;
    };
    if !started_directly() {
        return;
    }

    let mut arguments = Vec::new();
    for argument in std::env::args_os() {
        let Ok(argument) = CString::new(argument.into_vec()) else {
            return;
        };
        arguments.push(argument);
    }
    let mut environment = Vec::new();
    for (name, value) in std::env::vars_os() {
        if name == "GLIBC_TUNABLES" || name == RESTARTED {
            continue;
        }
        let mut entry = name.into_vec();
        entry.push(b'=');
        entry.extend(value.into_vec());
        let Ok(entry) = CString::new(entry) else {
            return;
        };
        environment.push(entry);
    }
    for entry in [format!("GLIBC_TUNABLES={}", with_assignment(&tunables, value)), format!("{RESTARTED}={marker}")] {
        let Ok(entry) = CString::new(entry) else {
            return;
        };
        environment.push(entry);
    }
    let mut argv: Vec<*mut c_char> = arguments.iter().map(|argument| argument.as_ptr().cast_mut()).collect();
    argv.push(std::ptr::null_mut());
    let mut envp: Vec<*mut c_char> = environment.iter().map(|entry| entry.as_ptr().cast_mut()).collect();
    envp.push(std::ptr::null_mut());
    // SAFETY: `argv` and `envp` are null-terminated arrays of pointers to NUL-terminated
    // strings owned by `arguments` and `environment`, which outlive the call and which the
    // kernel only reads; the path is an empty NUL-terminated string; `image` is an open
    // descriptor. The call replaces the process image or returns -1 and changes nothing, in
    // which case the solver runs on as it is. The system call is made directly because the
    // C library's `execveat` wrapper needs glibc 2.34 to link.
    unsafe {
        libc::syscall(
            libc::SYS_execveat,
            libc::c_long::from(image.as_raw_fd()),
            c"".as_ptr(),
            argv.as_ptr(),
            envp.as_ptr(),
            libc::c_long::from(libc::AT_EMPTY_PATH),
        );
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn restart(_disable: bool) {}

/// The value of the huge-page tunable glibc takes from this process's environment; 0 without
/// one. This is the request to `malloc`, not a measurement, and a locked system-wide setting
/// can overrule it: whether the kernel backs the memory with huge pages shows as
/// `AnonHugePages` in `/proc/<pid>/smaps_rollup`.
pub fn requested() -> u64 {
    let Ok(tunables) = std::env::var("GLIBC_TUNABLES") else {
        return 0;
    };
    assignment(&tunables).and_then(number).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_exact_assignment_counts_and_the_last_one_wins() {
        assert_eq!(assignment(""), None);
        assert_eq!(assignment("glibc.malloc.hugetlbx=1"), None);
        assert_eq!(assignment("xglibc.malloc.hugetlb=1:glibc.malloc.tcache_count=7"), None);
        assert_eq!(assignment("glibc.malloc.hugetlb=1"), Some("1"));
        assert_eq!(assignment("glibc.malloc.tcache_count=7:glibc.malloc.hugetlb=2"), Some("2"));
        assert_eq!(assignment("glibc.malloc.hugetlb=1:glibc.malloc.hugetlb=0"), Some("0"));
        assert_eq!(assignment("glibc.malloc.hugetlb=0:glibc.malloc.hugetlb=1"), Some("1"));
        // An entry without `=` is skipped in the middle and voids everything at the end.
        assert_eq!(assignment("bare:glibc.malloc.hugetlb=1"), Some("1"));
        assert_eq!(assignment("::glibc.malloc.hugetlb=1"), Some("1"));
        assert_eq!(assignment("glibc.malloc.hugetlb=1:bare"), None);
        assert_eq!(assignment("glibc.malloc.hugetlb=1:"), None);
        assert_eq!(assignment("glibc.malloc.hugetlb"), None);
        // So does a second `=` in any entry.
        assert_eq!(assignment("glibc.malloc.hugetlb=1=2:glibc.malloc.tcache_count=7"), None);
        assert_eq!(assignment("glibc.malloc.tcache_count=7=2:glibc.malloc.hugetlb=1"), None);
    }

    #[test]
    fn values_are_numbers_in_the_bases_glibc_reads() {
        assert_eq!(number("0"), Some(0));
        assert_eq!(number("1"), Some(1));
        assert_eq!(number("0x1"), Some(1));
        assert_eq!(number("0X200000"), Some(2 << 20));
        assert_eq!(number(" \t1"), Some(1));
        assert_eq!(number("+0x1"), Some(1));
        assert_eq!(number("0x+1"), None);
        assert_eq!(number("-1"), None);
        assert_eq!(number("00"), Some(0));
        assert_eq!(number("010"), Some(8));
        assert_eq!(number(""), None);
        assert_eq!(number("on"), None);
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn setting_the_tunable_keeps_the_other_entries() {
        assert_eq!(with_assignment("", "1"), "glibc.malloc.hugetlb=1");
        assert_eq!(
            with_assignment("glibc.malloc.tcache_count=7", "1"),
            "glibc.malloc.tcache_count=7:glibc.malloc.hugetlb=1"
        );
        assert_eq!(
            with_assignment("glibc.malloc.hugetlb=1:glibc.malloc.hugetlbx=3:bare:glibc.malloc.hugetlb=2", "0"),
            "glibc.malloc.hugetlbx=3:bare:glibc.malloc.hugetlb=0"
        );
    }

    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn the_test_binary_was_started_directly() {
        assert!(started_directly());
    }
}
