//! `sentri locate` and `sentri level`: where you are and what you can do.

use std::path::Path;

use anyhow::Result;
use sentri_app::{Basis, Config, Place, Sentri, settings};
use sentri_core::country;

pub async fn run(app: &Sentri, config: &Path, save: bool, city: Option<String>) -> Result<()> {
    let clues = app.locate().await;
    let show = |label: &str, place: Option<&Place>, missing: &str| {
        println!(
            "{label:<16}{}",
            place.map_or_else(|| missing.to_owned(), Place::label)
        );
    };
    show(
        "GitHub profile",
        clues.github.as_ref(),
        "no readable location",
    );
    show(
        "Network (IP)",
        clues.network.as_ref(),
        clues.network_error.as_deref().unwrap_or("unavailable"),
    );
    show("Time zone", Some(&clues.system), "unknown");
    let profile = &app.config().profile;
    let configured = Place {
        city: profile.home_city.clone(),
        country: profile.home_code(),
        ..Place::default()
    };
    show("Configured", Some(&configured), "nothing");

    let (mut place, basis) = clues.suggestion();
    if let Some(city) = city.map(|c| c.trim().to_owned()).filter(|c| !c.is_empty()) {
        if place.city.as_deref() != Some(city.as_str()) {
            place.region = None;
        }
        place.city = Some(city);
    } else {
        println!();
        if basis == Basis::Network {
            println!(
                "The network estimate is often the city of your Internet provider, not yours."
            );
        }
        if !save {
            println!("Nothing was changed. To set your location:");
            println!("  sentri locate --city Cusco   # the city you say");
            println!("  sentri locate --save         # {}", place.label());
            return Ok(());
        }
    }
    let changes = changes(&place);
    if changes.is_empty() {
        println!("Nothing to save.");
        return Ok(());
    }
    let saved = settings::save(config, &changes)?;
    println!("Location saved: {}", place.label());
    if let Some(backup) = saved.backup {
        println!("Backup: {}", backup.display());
    }
    Ok(())
}

/// Settings for the parts of `place` that are known; the rest stay as they
/// are. A new city clears the region of the previous one.
fn changes(place: &Place) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut set = |key: &str, value: &str| out.push((format!("profile.{key}"), value.to_owned()));
    if let Some(code) = place.country {
        set("country_code", code);
        set("country", country::name(code).unwrap_or(code));
    }
    if let Some(city) = &place.city {
        set("home_city", city);
        set("region", place.region.as_deref().unwrap_or_default());
    }
    if let Some(zone) = &place.timezone {
        set("timezone", zone);
    }
    out
}

pub fn level(config: &Path, level: Option<String>) -> Result<()> {
    let Some(level) = level else {
        println!("{}", Config::load(config)?.profile.level.as_str());
        return Ok(());
    };
    settings::save(config, &[("profile.level".into(), level.clone())])?;
    println!("Level saved: {level}. Run `sentri collect` to look for jobs at that level.");
    Ok(())
}

pub fn language(config: &Path, language: Option<String>) -> Result<()> {
    let Some(language) = language else {
        println!("{}", Config::load(config)?.profile.language.as_str());
        return Ok(());
    };
    settings::save(config, &[("profile.language".into(), language.clone())])?;
    println!("Language saved: {language}.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_only_what_is_known() {
        let place = Place {
            city: Some("Cusco".into()),
            country: Some("PE"),
            ..Place::default()
        };
        let keys: Vec<String> = changes(&place).into_iter().map(|(k, _)| k).collect();
        assert_eq!(
            keys,
            [
                "profile.country_code",
                "profile.country",
                "profile.home_city",
                "profile.region"
            ]
        );
        assert_eq!(changes(&Place::default()), []);
    }

    #[test]
    fn location_and_level_reach_the_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            "[profile]\nhome_city = \"Lima\"\nregion = \"Lima\"\n",
        )
        .unwrap();
        level(&path, Some("junior".into())).unwrap();
        language(&path, Some("spanish".into())).unwrap();
        let place = Place {
            city: Some("Cusco".into()),
            country: Some("PE"),
            ..Place::default()
        };
        settings::save(&path, &changes(&place)).unwrap();
        let profile = Config::load(&path).unwrap().profile;
        assert_eq!(profile.level, sentri_core::Level::Junior);
        assert_eq!(profile.language, sentri_core::Language::Spanish);
        assert_eq!(profile.home_city.as_deref(), Some("Cusco"));
        assert_ne!(profile.region.as_deref(), Some("Lima"));
        assert_eq!(profile.home_code(), Some("PE"));
    }
}
