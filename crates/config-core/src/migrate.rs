//! Pure-function schema migration framework.
//!
//! `MIGRATIONS[i]` upgrades a document from schema version `i + 1` to `i + 2`
//! by mutating the raw TOML table. Documents from the future are never
//! migrated down and never rewritten by this build (read-only protection).
//!
//! First real step: v1 -> v2 (T5.2) — `animation.duration_ms` becomes
//! `animation.max_duration_ms` and `[clock]` (hour12/timezone) is added.

use crate::{ConfigError, CURRENT_SCHEMA_VERSION, MIN_SCHEMA_VERSION};

/// One migration step: `v -> v+1` over the raw table. Steps must be total and
/// deterministic (no I/O, no clock, no randomness) so they are unit-testable.
pub type MigrationFn = fn(&mut toml::Table) -> Result<(), String>;

/// v1 -> v2 (T5.2): rename `animation.duration_ms` ->
/// `animation.max_duration_ms` and introduce the `[clock]` section.
///
/// Pure table rewrite; serde validates the result afterwards, so wrong
/// types inside `[animation]`/`[clock]` surface as ordinary parse errors.
fn migrate_v1_to_v2(table: &mut toml::Table) -> Result<(), String> {
    if let Some(animation) = table
        .get_mut("animation")
        .and_then(toml::Value::as_table_mut)
    {
        if let Some(duration) = animation.remove("duration_ms") {
            // Precedence: when a file carries both keys, the v2 spelling
            // `max_duration_ms` wins and the legacy `duration_ms` is
            // dropped (never silently re-applied over the newer value).
            animation
                .entry("max_duration_ms".to_string())
                .or_insert(duration);
        }
    }
    // `[clock]` exists in every v2 document; a present-but-wrong table is
    // left untouched — serde's deny_unknown_fields reports it faithfully.
    if !table.get("clock").is_some_and(toml::Value::is_table) {
        let mut clock = toml::Table::new();
        clock.insert("hour12".into(), toml::Value::Boolean(false));
        clock.insert("timezone".into(), toml::Value::String(String::new()));
        table.insert("clock".into(), toml::Value::Table(clock));
    }
    Ok(())
}

/// v2 -> v3 (Glass UI): seed frosted-glass fields (`opacity`, `blur`,
/// `corner_radius_px`) under `[appearance]` when absent, preserving any
/// user-supplied values.
fn migrate_v2_to_v3(table: &mut toml::Table) -> Result<(), String> {
    if !table.get("appearance").is_some_and(toml::Value::is_table) {
        if table.contains_key("appearance") {
            // Non-table `[appearance]` — leave untouched so serde reports parse error.
            return Ok(());
        }
        table.insert("appearance".into(), toml::Value::Table(toml::Table::new()));
    }
    if let Some(appearance) = table
        .get_mut("appearance")
        .and_then(toml::Value::as_table_mut)
    {
        appearance
            .entry("opacity".to_string())
            .or_insert(toml::Value::Integer(i64::from(crate::DEFAULT_OPACITY)));
        appearance
            .entry("blur".to_string())
            .or_insert(toml::Value::Boolean(true));
        appearance
            .entry("corner_radius_px".to_string())
            .or_insert(toml::Value::Integer(i64::from(
                crate::DEFAULT_CORNER_RADIUS_PX,
            )));
        appearance
            .entry("font_family".to_string())
            .or_insert(toml::Value::String(crate::DEFAULT_FONT_FAMILY.to_string()));
        appearance
            .entry("font_cjk_family".to_string())
            .or_insert(toml::Value::String(
                crate::DEFAULT_CJK_FONT_FAMILY.to_string(),
            ));
        appearance
            .entry("font_mono_family".to_string())
            .or_insert(toml::Value::String(
                crate::DEFAULT_MONO_FONT_FAMILY.to_string(),
            ));
        appearance
            .entry("font_size_pt".to_string())
            .or_insert(toml::Value::Integer(i64::from(crate::DEFAULT_FONT_SIZE_PT)));
    }
    Ok(())
}

/// Registered steps; `MIGRATIONS[i]` upgrades v`i+1` -> v`i+2`.
pub const MIGRATIONS: &[MigrationFn] = &[migrate_v1_to_v2, migrate_v2_to_v3];

/// Read the top-level `schema_version` without deserializing the whole model.
pub fn extract_schema_version(table: &toml::Table) -> Result<i64, ConfigError> {
    match table.get("schema_version") {
        None => Err(ConfigError::MissingSchemaVersion),
        Some(toml::Value::Integer(v)) if *v >= 0 => Ok(*v),
        Some(other) => Err(ConfigError::InvalidSchemaVersion {
            value: other.to_string(),
        }),
    }
}

/// Migrate a parsed document forward to [`CURRENT_SCHEMA_VERSION`].
///
/// - `from == CURRENT_SCHEMA_VERSION`: identity (no table mutation beyond
///   normalizing the stored version integer).
/// - `from > CURRENT_SCHEMA_VERSION`: refused, callers must treat the file as
///   read-only; this build must not downgrade or silently drop future fields.
/// - `from < MIN_SCHEMA_VERSION`: refused as unknown/garbage.
pub fn migrate_to_current(mut table: toml::Table, from: i64) -> Result<toml::Table, ConfigError> {
    if from < MIN_SCHEMA_VERSION {
        return Err(ConfigError::UnknownVersion { found: from });
    }
    if from > CURRENT_SCHEMA_VERSION {
        return Err(ConfigError::FutureVersion {
            found: from,
            supported: CURRENT_SCHEMA_VERSION,
        });
    }
    for step in from..CURRENT_SCHEMA_VERSION {
        let migrate = MIGRATIONS
            .get((step - MIN_SCHEMA_VERSION) as usize)
            .ok_or(ConfigError::UnknownVersion { found: step })?;
        migrate(&mut table).map_err(|detail| ConfigError::Parse {
            detail: format!("migration v{step} -> v{} failed: {detail}", step + 1),
        })?;
    }
    table.insert(
        "schema_version".into(),
        toml::Value::Integer(CURRENT_SCHEMA_VERSION),
    );
    Ok(table)
}

#[cfg(test)]
mod step_tests {
    use super::*;

    #[test]
    fn current_version_is_identity() {
        let table: toml::Table = toml::from_str(
            "schema_version = 3\n[panel]\nheight_px = 42\nmodules = [\"clock\"]\n[clock]\nhour12 = true\n",
        )
        .expect("fixture parses");
        let migrated = migrate_to_current(table.clone(), 3).expect("v3 migrates");
        assert_eq!(migrated, table);
    }

    #[test]
    fn v1_step_renames_duration_and_seeds_clock() {
        let table: toml::Table = toml::from_str(
            "schema_version = 1\n[animation]\nenable_animations = true\nduration_ms = 250\n",
        )
        .expect("fixture parses");
        let migrated = migrate_to_current(table, 1).expect("v1 migrates");
        assert_eq!(migrated["schema_version"], toml::Value::Integer(3));
        let animation = migrated["animation"].as_table().expect("animation table");
        assert_eq!(animation.get("duration_ms"), None);
        assert_eq!(
            animation.get("max_duration_ms"),
            Some(&toml::Value::Integer(250))
        );
        let clock = migrated["clock"].as_table().expect("clock table added");
        assert_eq!(clock.get("hour12"), Some(&toml::Value::Boolean(false)));
        assert_eq!(
            clock.get("timezone"),
            Some(&toml::Value::String(String::new()))
        );
        let appearance = migrated["appearance"]
            .as_table()
            .expect("appearance table added");
        assert_eq!(
            appearance.get("opacity"),
            Some(&toml::Value::Integer(i64::from(crate::DEFAULT_OPACITY)))
        );
        assert_eq!(appearance.get("blur"), Some(&toml::Value::Boolean(true)));
        assert_eq!(
            appearance.get("corner_radius_px"),
            Some(&toml::Value::Integer(i64::from(
                crate::DEFAULT_CORNER_RADIUS_PX
            )))
        );
        assert_eq!(
            appearance.get("font_family"),
            Some(&toml::Value::String(crate::DEFAULT_FONT_FAMILY.into()))
        );
        assert_eq!(
            appearance.get("font_cjk_family"),
            Some(&toml::Value::String(crate::DEFAULT_CJK_FONT_FAMILY.into()))
        );
        assert_eq!(
            appearance.get("font_mono_family"),
            Some(&toml::Value::String(crate::DEFAULT_MONO_FONT_FAMILY.into()))
        );
        assert_eq!(
            appearance.get("font_size_pt"),
            Some(&toml::Value::Integer(i64::from(
                crate::DEFAULT_FONT_SIZE_PT
            )))
        );
    }

    #[test]
    fn v2_step_seeds_glass_defaults_and_preserves_existing() {
        let table: toml::Table =
            toml::from_str("schema_version = 2\n[appearance]\ntheme = \"light\"\nopacity = 65\n")
                .expect("fixture parses");
        let migrated = migrate_to_current(table, 2).expect("v2 migrates");
        assert_eq!(migrated["schema_version"], toml::Value::Integer(3));
        let appearance = migrated["appearance"].as_table().unwrap();
        assert_eq!(
            appearance.get("theme"),
            Some(&toml::Value::String("light".into()))
        );
        assert_eq!(appearance.get("opacity"), Some(&toml::Value::Integer(65)));
        assert_eq!(appearance.get("blur"), Some(&toml::Value::Boolean(true)));
    }

    #[test]
    fn v1_step_keeps_an_existing_clock_section() {
        // A v1 file that already carries [clock] (hand-merged) keeps its
        // values; serde validates the contents after migration.
        let table: toml::Table =
            toml::from_str("schema_version = 1\n[clock]\nhour12 = true\n").expect("parses");
        let migrated = migrate_to_current(table, 1).expect("v1 migrates");
        assert_eq!(
            migrated["clock"].as_table().unwrap().get("hour12"),
            Some(&toml::Value::Boolean(true)),
            "existing clock values must survive"
        );
    }

    #[test]
    fn future_version_is_refused() {
        let err = migrate_to_current(toml::Table::new(), CURRENT_SCHEMA_VERSION + 1).unwrap_err();
        assert_eq!(
            err,
            ConfigError::FutureVersion {
                found: CURRENT_SCHEMA_VERSION + 1,
                supported: CURRENT_SCHEMA_VERSION
            }
        );
    }

    #[test]
    fn zero_version_is_unknown() {
        assert_eq!(
            migrate_to_current(toml::Table::new(), 0).unwrap_err(),
            ConfigError::UnknownVersion { found: 0 }
        );
    }
}
