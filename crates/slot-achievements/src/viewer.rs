//! Offline-capable achievement viewer & safe credential helper for `slot.apex`.
//!
//! Reads the local cache written by the RetroAchievements worker (`Saves/RetroAchievements/<md5>`)
//! so the in-game Achievements list, PCB trophy sticker, and Gamebit panel all work with zero
//! lock contention and 100% offline reliability.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::badges;
use crate::storage::{self, Config, Game, Unlock};

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum Filter {
    #[default]
    All,
    Locked,
    Unlocked,
}

impl Filter {
    pub fn next(self) -> Filter {
        match self {
            Filter::All => Filter::Locked,
            Filter::Locked => Filter::Unlocked,
            Filter::Unlocked => Filter::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Locked => "Locked",
            Filter::Unlocked => "Unlocked",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AchievementRow {
    pub id: u32,
    pub title: String,
    pub description: String,
    pub points: u32,
    pub badge_name: String,
    pub badge_path: Option<PathBuf>,
    pub unlocked: bool,
    pub synced: bool,
    pub earned_at: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameProgress {
    pub game_id: u32,
    pub title: String,
    pub hash: String,
    pub earned_count: usize,
    pub total_count: usize,
    pub earned_points: u32,
    pub total_points: u32,
    pub entries: Vec<AchievementRow>,
}

impl GameProgress {
    pub fn filtered(&self, filter: Filter) -> Vec<&AchievementRow> {
        self.entries
            .iter()
            .filter(|e| match filter {
                Filter::All => true,
                Filter::Locked => !e.unlocked,
                Filter::Unlocked => e.unlocked,
            })
            .collect()
    }

    pub fn compact_badge(&self) -> String {
        format!("{}/{}", self.earned_count, self.total_count)
    }

    pub fn completion_percent(&self) -> u8 {
        if self.total_count == 0 {
            return 0;
        }
        ((self.earned_count * 100) / self.total_count).min(100) as u8
    }
}

fn account_dir(root: &Path, username: &str) -> PathBuf {
    let account = format!("{:x}", md5::compute(username.to_lowercase()));
    root.join("Saves/RetroAchievements").join(account)
}

/// Reads the configured username (without ever returning passwords or tokens).
pub fn configured_username(root: &Path) -> Option<(String, bool)> {
    let path = root.join("Config/retroachievements.toml");
    let cfg = Config::read(&path).ok()?;
    (!cfg.username.is_empty()).then_some((cfg.username, cfg.enabled))
}

/// Result of verifying or logging in to RetroAchievements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginResult {
    pub username: String,
    pub score: u64,
    pub softcore_score: u64,
}

/// Loads cached achievements and local unlock status for a ROM hash.
pub fn load_game_progress(root: &Path, hash: &str) -> Option<GameProgress> {
    let (username, _) = configured_username(root)?;
    load_game_progress_for(root, &username, hash)
}

pub fn load_game_progress_for(root: &Path, username: &str, hash: &str) -> Option<GameProgress> {
    let dir = account_dir(root, username);
    // slot-achievements stores cached game JSON directly under `<account>/<hash>.json`
    // as a 2-element tuple `[Game, [unlocked_id, ...]]`. Support bare `Game` as fallback.
    let primary = dir.join(format!("{hash}.json"));
    let legacy = dir.join("games").join(format!("{hash}.json"));
    let game_path = if primary.is_file() { primary } else { legacy };
    let (game, server_unlocked): (Game, BTreeSet<u32>) =
        if let Ok(pair) = storage::read::<(Game, BTreeSet<u32>)>(&game_path) {
            pair
        } else {
            (storage::read::<Game>(&game_path).ok()?, BTreeSet::new())
        };
    let unlocks_path = dir.join("unlocks.json");
    let unlocks: std::collections::BTreeMap<u32, Unlock> = if unlocks_path.exists() {
        storage::read(&unlocks_path).unwrap_or_default()
    } else {
        std::collections::BTreeMap::new()
    };

    let has_core = game.achievements.iter().any(|a| a.flags == 3);
    let mut earned_count = 0usize;
    let mut earned_points = 0u32;
    let mut total_points = 0u32;
    let entries: Vec<AchievementRow> = game
        .achievements
        .iter()
        .filter(|a| !has_core || a.flags == 3)
        .map(|a| {
            total_points = total_points.saturating_add(a.points);
            let unlock = unlocks.get(&a.id);
            let on_server = server_unlocked.contains(&a.id);
            let unlocked = on_server || unlock.is_some();
            if unlocked {
                earned_count += 1;
                earned_points = earned_points.saturating_add(a.points);
            }
            let badge_path = badges::path(&dir, &a.badge).filter(|p| p.is_file());
            AchievementRow {
                id: a.id,
                title: a.title.clone(),
                description: a.description.clone(),
                points: a.points,
                badge_name: a.badge.clone(),
                badge_path,
                unlocked,
                synced: on_server || unlock.is_some_and(|u| u.synced),
                earned_at: unlock.map(|u| u.earned_at),
            }
        })
        .collect();

    Some(GameProgress {
        game_id: game.id,
        title: game.title,
        hash: hash.to_string(),
        earned_count,
        total_count: entries.len(),
        earned_points,
        total_points,
        entries,
    })
}

/// Looks up cached achievements for a specific ROM path via the account's `library.json` index.
pub fn load_game_progress_for_rom(root: &Path, rom: &Path) -> Option<GameProgress> {
    let (username, _) = configured_username(root)?;
    let dir = account_dir(root, &username);
    let hash = crate::library::indexed(&dir)
        .into_iter()
        .find(|(path, _)| path == rom)
        .map(|(_, hash)| hash)?;
    load_game_progress_for(root, &username, &hash)
}

/// Lists all cached game hashes and summary stats for Gamebit's RetroAchievements panel.
pub fn list_cached_games(root: &Path) -> Vec<GameProgress> {
    let Some((username, _)) = configured_username(root) else {
        return Vec::new();
    };
    let adir = account_dir(root, &username);
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let scan_dirs = [adir.clone(), adir.join("games")];
    for games_dir in scan_dirs {
        let Ok(entries) = std::fs::read_dir(&games_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Some(hash) = p.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if matches!(hash, "unlocks" | "library" | "auth") {
                continue;
            }
            if !seen.insert(hash.to_string()) {
                continue;
            }
            if let Some(mut prog) = load_game_progress_for(root, &username, hash) {
                prog.entries.clear();
                out.push(prog);
            }
        }
    }
    out.sort_by_key(|a| a.title.to_lowercase());
    out
}

fn write_auth_cache(root: &Path, username: &str, token: &str) {
    let dir = account_dir(root, username);
    if std::fs::create_dir_all(&dir).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        let auth = storage::Auth {
            username: username.to_string(),
            token: token.to_string(),
        };
        let _ = storage::write(&dir.join("auth.json"), &auth);
    }
}

fn login2_call(fields: &[(&str, &str)]) -> Result<(String, String, u64, u64), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(10)))
        .max_redirects(0)
        .user_agent(concat!(
            "slot/",
            env!("CARGO_PKG_VERSION"),
            " rcheevos/12.2.1"
        ))
        .build()
        .into();
    let mut response = agent
        .post("https://retroachievements.org/dorequest.php")
        .send_form(fields.iter().copied())
        .map_err(|_| "Cannot reach retroachievements.org (check Wi-Fi)".to_string())?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_vec()
        .map_err(|_| "Cannot reach retroachievements.org (check Wi-Fi)".to_string())?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid RetroAchievements response")?;
    if value.get("Success") != Some(&serde_json::Value::Bool(true)) {
        let msg = value
            .get("Error")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Invalid username or password");
        return Err(msg.to_string());
    }
    let user = value["User"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Invalid RetroAchievements response".to_string())?;
    let token = value["Token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Invalid RetroAchievements response".to_string())?;
    let score = value["Score"].as_u64().unwrap_or(0);
    let softcore_score = value["SoftcoreScore"].as_u64().unwrap_or(0);
    Ok((user.to_string(), token.to_string(), score, softcore_score))
}

/// Logs in to RetroAchievements via `dorequest.php?r=login2`, exchanges the password for an
/// emulator token, and saves ONLY `username` + `token` (never plaintext passwords).
pub fn login_with_password(
    root: &Path,
    username: &str,
    password: &str,
    enabled: bool,
    badges: bool,
) -> Result<LoginResult, String> {
    let user_in = username.trim();
    if user_in.is_empty() || password.is_empty() {
        return Err("Username and password are required".into());
    }
    let (canonical_user, token, score, softcore_score) =
        login2_call(&[("r", "login2"), ("u", user_in), ("p", password)])?;
    write_token_config(root, &canonical_user, &token, enabled, badges)?;
    write_auth_cache(root, &canonical_user, &token);
    crate::request_config_reload(root);
    Ok(LoginResult {
        username: canonical_user,
        score,
        softcore_score,
    })
}

/// Verifies an emulator token against `dorequest.php?r=login2` and saves it securely.
pub fn verify_token_and_save(
    root: &Path,
    username: &str,
    token: &str,
    enabled: bool,
    badges: bool,
) -> Result<LoginResult, String> {
    let user_in = username.trim();
    let tok_in = token.trim();
    if user_in.is_empty() || tok_in.is_empty() {
        return Err("Username and token are required".into());
    }
    let (canonical_user, verified_token, score, softcore_score) =
        login2_call(&[("r", "login2"), ("u", user_in), ("t", tok_in)])?;
    write_token_config(root, &canonical_user, &verified_token, enabled, badges)?;
    write_auth_cache(root, &canonical_user, &verified_token);
    crate::request_config_reload(root);
    Ok(LoginResult {
        username: canonical_user,
        score,
        softcore_score,
    })
}

/// Updates `enabled` and `badges` flags in `Config/retroachievements.toml` while preserving
/// stored credentials, and signals the background worker to reload immediately.
pub fn update_enabled(root: &Path, enabled: bool, badges: bool) -> Result<String, String> {
    let path = root.join("Config/retroachievements.toml");
    let cfg = Config::read(&path).map_err(|e| e.to_string())?;
    if cfg.username.trim().is_empty() {
        return Err("No RetroAchievements account configured".into());
    }
    let token = if !cfg.token.is_empty() {
        cfg.token
    } else {
        let auth_path = account_dir(root, &cfg.username).join("auth.json");
        storage::read::<storage::Auth>(&auth_path)
            .map(|a| a.token)
            .unwrap_or_default()
    };
    if token.is_empty() {
        return Err("Account has no emulator token; please sign in again".into());
    }
    write_token_config(root, &cfg.username, &token, enabled, badges)?;
    Ok(cfg.username)
}

/// Removes `Config/retroachievements.toml` and notifies the worker to stop syncing.
pub fn clear_config(root: &Path) -> Result<(), String> {
    let path = root.join("Config/retroachievements.toml");
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err("Cannot remove RetroAchievements config".into()),
    }
    crate::request_config_reload(root);
    Ok(())
}

/// Saves a RetroAchievements config using an emulator login token (never stores plaintext passwords).
pub fn write_token_config(
    root: &Path,
    username: &str,
    token: &str,
    enabled: bool,
    badges: bool,
) -> Result<(), String> {
    let dir = root.join("Config");
    std::fs::create_dir_all(&dir).map_err(|_| "Cannot create Config directory")?;
    let path = dir.join("retroachievements.toml");
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let text = format!(
        "enabled = {enabled}\nusername = \"{}\"\ntoken = \"{}\"\nbadges = {badges}\n",
        esc(username.trim()),
        esc(token.trim()),
    );
    slot_store::atomic_write(&path, text.as_bytes())
        .map_err(|_| "Cannot save RetroAchievements config".to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    crate::request_config_reload(root);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{Achievement, Game};

    #[test]
    fn loads_offline_game_progress_and_filters() {
        let dir = tempfile::tempdir().unwrap();
        write_token_config(dir.path(), "Hector", "tok123", true, true).unwrap();
        let adir = account_dir(dir.path(), "Hector");
        std::fs::create_dir_all(adir.join("games")).unwrap();
        let game = Game {
            presence: String::new(),
            id: 42,
            console: 5,
            title: "Metroid Fusion".into(),
            achievements: vec![
                Achievement {
                    badge: "100".into(),
                    id: 1,
                    title: "First Boss".into(),
                    description: "Beat Arachnus".into(),
                    points: 10,
                    flags: 3,
                    definition: "0=0".into(),
                },
                Achievement {
                    badge: "101".into(),
                    id: 2,
                    title: "100% Items".into(),
                    description: "Collect all items".into(),
                    points: 25,
                    flags: 3,
                    definition: "0=0".into(),
                },
            ],
        };
        storage::write(&adir.join("games/deadbeef.json"), &game).unwrap();
        let mut store = storage::Store::open(dir.path(), "Hector").unwrap();
        store
            .record(Unlock {
                id: 1,
                hash: "deadbeef".into(),
                earned_at: 1_700_000_000,
                synced: true,
            })
            .unwrap();

        let prog = load_game_progress(dir.path(), "deadbeef").unwrap();
        assert_eq!(prog.compact_badge(), "1/2");
        assert_eq!(prog.earned_points, 10);
        assert_eq!(prog.total_points, 35);
        assert_eq!(prog.completion_percent(), 50);
        assert_eq!(prog.filtered(Filter::Unlocked).len(), 1);
        assert_eq!(prog.filtered(Filter::Locked).len(), 1);
        assert_eq!(prog.filtered(Filter::All).len(), 2);

        let cached = list_cached_games(dir.path());
        assert_eq!(cached.len(), 1);
        assert_eq!(cached[0].title, "Metroid Fusion");
    }

    #[test]
    fn loads_tuple_cache_and_merges_server_unlocks() {
        let dir = tempfile::tempdir().unwrap();
        write_token_config(dir.path(), "Tester", "tok", true, true).unwrap();
        let adir = account_dir(dir.path(), "Tester");
        std::fs::create_dir_all(&adir).unwrap();
        let game = Game {
            presence: String::new(),
            id: 99,
            console: 5,
            title: "Pokemon Emerald".into(),
            achievements: vec![
                Achievement {
                    badge: "1".into(),
                    id: 10,
                    title: "First Badge".into(),
                    description: "Win".into(),
                    points: 5,
                    flags: 3,
                    definition: "0=0".into(),
                },
                Achievement {
                    badge: "2".into(),
                    id: 20,
                    title: "Second Badge".into(),
                    description: "Win".into(),
                    points: 10,
                    flags: 3,
                    definition: "0=0".into(),
                },
                Achievement {
                    badge: "3".into(),
                    id: 30,
                    title: "Unofficial".into(),
                    description: "Ignore".into(),
                    points: 50,
                    flags: 5,
                    definition: "0=0".into(),
                },
            ],
        };
        let server_ids: BTreeSet<u32> = [10].into();
        storage::write(&adir.join("abcd1234.json"), &(&game, &server_ids)).unwrap();
        let mut store = storage::Store::open(dir.path(), "Tester").unwrap();
        store
            .record(Unlock {
                id: 20,
                hash: "abcd1234".into(),
                earned_at: 1_700_000_000,
                synced: false,
            })
            .unwrap();

        let prog = load_game_progress(dir.path(), "abcd1234").unwrap();
        assert_eq!(prog.total_count, 2);
        assert_eq!(prog.earned_count, 2);
        assert_eq!(prog.earned_points, 15);
        assert!(prog.entries[0].unlocked && prog.entries[0].synced);
        assert!(prog.entries[1].unlocked && !prog.entries[1].synced);
    }

    #[test]
    fn update_enabled_and_clear_config_preserve_and_remove_credentials() {
        let dir = tempfile::tempdir().unwrap();
        write_token_config(dir.path(), "Tester", "secret-tok", true, true).unwrap();
        assert_eq!(
            configured_username(dir.path()),
            Some(("Tester".into(), true))
        );

        let user = update_enabled(dir.path(), false, true).unwrap();
        assert_eq!(user, "Tester");
        assert_eq!(
            configured_username(dir.path()),
            Some(("Tester".into(), false))
        );

        let user = update_enabled(dir.path(), true, false).unwrap();
        assert_eq!(user, "Tester");
        assert_eq!(
            configured_username(dir.path()),
            Some(("Tester".into(), true))
        );

        clear_config(dir.path()).unwrap();
        assert_eq!(configured_username(dir.path()), None);
    }

    #[test]
    #[ignore = "live RetroAchievements login check; requires RA_TEST_USER and RA_TEST_PASS env vars"]
    fn live_login_from_env_writes_token_only_config() {
        let user = std::env::var("RA_TEST_USER").expect("RA_TEST_USER required");
        let pass = std::env::var("RA_TEST_PASS").expect("RA_TEST_PASS required");
        let dir = tempfile::tempdir().unwrap();
        let res = login_with_password(dir.path(), &user, &pass, true, true).unwrap();
        assert_eq!(res.username.to_lowercase(), user.to_lowercase());

        let cfg_path = dir.path().join("Config/retroachievements.toml");
        let text = std::fs::read_to_string(&cfg_path).unwrap();
        assert!(text.contains("token = \""), "expected token field");
        assert!(!text.contains("password"), "must never store password");
        assert!(!text.contains(&pass), "must never leak password");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&cfg_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let auth_path = account_dir(dir.path(), &res.username).join("auth.json");
        assert!(auth_path.is_file(), "expected auth.json cache");
    }
}
