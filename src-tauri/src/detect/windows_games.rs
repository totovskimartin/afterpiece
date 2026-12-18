#![cfg(windows)]

//! The games Windows itself knows about.
//!
//! Game Bar keeps a list of every game it has recognised on this PC, from any
//! store or launcher (Steam, Epic, Battle.net, Riot, Game Pass, standalone
//! installs), in the registry under `GameConfigStore\Children`. A process
//! whose program is on that list is a game, even when Afterpiece's own list
//! has never heard of it.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ,
};

/// New games show up in the list when first played; look again this often.
const REFRESH: Duration = Duration::from_secs(60);

struct Cache {
    read_at: Instant,
    /// Lower-case program names without `.exe`, e.g. `rocketleague`.
    stems: HashSet<String>,
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

/// Whether Windows lists a program with this name (without `.exe`) as a game.
pub fn is_windows_game(exe_stem: &str) -> bool {
    if exe_stem.is_empty() {
        return false;
    }
    let Ok(mut cache) = CACHE.lock() else {
        return false;
    };
    if cache.as_ref().is_none_or(|c| c.read_at.elapsed() > REFRESH) {
        *cache = Some(Cache {
            read_at: Instant::now(),
            stems: read_list().into_iter().filter_map(|path| stem_of(&path)).collect(),
        });
    }
    cache
        .as_ref()
        .is_some_and(|c| c.stems.contains(&exe_stem.to_ascii_lowercase()))
}

fn stem_of(path: &str) -> Option<String> {
    let name = path.rsplit(['\\', '/']).next()?;
    let stem = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name);
    (!stem.is_empty()).then(|| stem.to_ascii_lowercase())
}

/// The full paths of the programs Game Bar has recognised as games.
pub fn read_list() -> Vec<String> {
    let mut paths = Vec::new();
    unsafe {
        let mut root = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!("System\\GameConfigStore\\Children"), 0, KEY_READ, &mut root)
            != ERROR_SUCCESS
        {
            return paths;
        }
        let mut index = 0u32;
        loop {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            let status = RegEnumKeyExW(root, index, PWSTR(name.as_mut_ptr()), &mut len, None, PWSTR::null(), None, None);
            if status != ERROR_SUCCESS {
                break;
            }
            index += 1;
            let mut value = [0u16; 1024];
            let mut size = (value.len() * 2) as u32;
            let read = RegGetValueW(
                root,
                PCWSTR(name.as_ptr()),
                w!("MatchedExeFullPath"),
                RRF_RT_REG_SZ,
                None,
                Some(value.as_mut_ptr() as *mut _),
                Some(&mut size),
            );
            if read == ERROR_SUCCESS {
                let chars = (size as usize / 2).saturating_sub(1).min(value.len());
                let path = String::from_utf16_lossy(&value[..chars]);
                if !path.trim().is_empty() {
                    paths.push(path);
                }
            }
        }
        let _ = RegCloseKey(root);
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_names_are_matched_without_path_or_case() {
        assert_eq!(stem_of(r"F:\Rocket League\Binaries\Win64\RocketLeague.exe").as_deref(), Some("rocketleague"));
        assert_eq!(stem_of(r"C:\Games\cs2.EXE").as_deref(), Some("cs2"));
        assert_eq!(stem_of(""), None);
    }

    /// On this PC Game Bar's list is not empty, and reading it never fails;
    /// on a PC without one it is simply empty.
    #[test]
    fn reads_the_list_without_failing() {
        let list = read_list();
        eprintln!("Windows knows {} games", list.len());
        assert!(list.iter().all(|path| !path.is_empty()));
    }
}
