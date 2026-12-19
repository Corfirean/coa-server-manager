//! Transparent staging-time compatibility shims for legacy AzerothCore module sources.
//!
//! Never modifies upstream source caches; rewrites only staged copies inside the build cache and
//! records every applied transformation so the build log documents it cleanly.

/// Rewrites unambiguous renamed `PlayerScript` override methods from older AzerothCore baselines
/// (`OnLogin` -> `OnPlayerLogin`, `OnLogout` -> `OnPlayerLogout`, etc.) only when the file
/// declares a `PlayerScript` subclass and the signature uses `override`.
pub fn apply_staging_compat_shims(source: &str, rel_path: &str) -> (String, Vec<String>) {
    let mut notes = Vec::new();
    let has_player_script = source.contains("public PlayerScript")
        || source.contains("public  PlayerScript")
        || source.contains(": PlayerScript");
    if !has_player_script {
        return (source.to_string(), notes);
    }

    const RENAMES: &[(&str, &str)] = &[
        ("OnLogin(", "OnPlayerLogin("),
        ("OnLogout(", "OnPlayerLogout("),
        ("OnLevelChanged(", "OnPlayerLevelChanged("),
        ("OnGiveXP(", "OnPlayerGiveXP("),
        ("OnBeforeTeleport(", "OnPlayerBeforeTeleport("),
    ];

    let mut out = String::with_capacity(source.len());
    for (idx, line) in source.split_inclusive('\n').enumerate() {
        let trimmed = line.trim();
        let is_comment = trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*');
        let mut updated = line.to_string();

        if !is_comment && line.contains("override") {
            for (old_sig, new_sig) in RENAMES {
                if let Some(pos) = updated.find(old_sig) {
                    // Ensure whole method identifier boundary (not e.g. `MyOnLogin(` or `OnPlayerLogin(`).
                    let prev_ok = pos == 0
                        || !updated.as_bytes()[pos - 1].is_ascii_alphanumeric()
                            && updated.as_bytes()[pos - 1] != b'_';
                    let decl_ok = updated[..pos].contains("void ")
                        || updated[..pos].contains("bool ")
                        || updated[..pos].trim().is_empty();
                    if prev_ok && decl_ok {
                        updated.replace_range(pos..pos + old_sig.len(), new_sig);
                        notes.push(format!(
                            "{rel_path}:{}: legacy PlayerScript hook `{}` -> `{}`",
                            idx + 1,
                            old_sig.trim_end_matches('('),
                            new_sig.trim_end_matches('(')
                        ));
                    }
                }
            }
        }
        out.push_str(&updated);
    }

    (out, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_legacy_playerscript_overrides_only_inside_playerscript_files() {
        let src = r#"
class MyModPlayer : public PlayerScript
{
public:
    void OnLogin(Player* player) override { }
    void OnLogout(Player* player) override { }
    void OnLevelChanged(Player* player, uint8 oldLevel) override { }
    void CustomOnLogin(Player* player) override { }
    // void OnLogin(Player* player) override {}
};
"#;
        let (patched, notes) = apply_staging_compat_shims(src, "src/MyMod.cpp");
        assert!(patched.contains("void OnPlayerLogin(Player* player) override"));
        assert!(patched.contains("void OnPlayerLogout(Player* player) override"));
        assert!(patched.contains("void OnPlayerLevelChanged(Player* player, uint8 oldLevel) override"));
        assert!(patched.contains("void CustomOnLogin(Player* player) override"));
        assert!(patched.contains("// void OnLogin(Player* player) override"));
        assert_eq!(notes.len(), 3);
    }

    #[test]
    fn leaves_non_playerscript_files_untouched() {
        let src = "class Foo : public WorldScript {\n    void OnLogin(Player* p) override {}\n};\n";
        let (patched, notes) = apply_staging_compat_shims(src, "src/Foo.cpp");
        assert_eq!(patched, src);
        assert!(notes.is_empty());
    }
}
