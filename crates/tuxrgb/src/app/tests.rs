//! The application driven through its messages.

use super::*;

mod presence_tests {
    use super::Presence;

    fn keys(p: &Presence<u32>) -> Vec<(&'static str, bool)> {
        p.items.iter().map(|i| (i.key, i.closing)).collect()
    }

    #[test]
    fn items_close_in_place_reopen_and_go_away() {
        let mut p = Presence::default();
        p.sync(vec![("a", 1), ("b", 2), ("c", 3)]);
        assert!(p.items.iter().all(super::Present::fresh));
        p.settle();
        assert!(p.items.iter().all(|i| !i.fresh()));
        // "b" no longer applies: it closes where it was.
        p.sync(vec![("a", 1), ("c", 3)]);
        assert_eq!(keys(&p), [("a", false), ("b", true), ("c", false)]);
        // Something new appears while "b" is closing.
        p.sync(vec![("a", 1), ("c", 3), ("d", 4)]);
        assert_eq!(
            keys(&p),
            [("a", false), ("b", true), ("c", false), ("d", false)]
        );
        assert!(p.items[3].fresh() && !p.items[0].fresh());
        // "b" comes back before it finished collapsing: one item, open.
        p.sync(vec![("a", 1), ("b", 5), ("c", 3), ("d", 4)]);
        assert_eq!(
            keys(&p),
            [("a", false), ("b", false), ("c", false), ("d", false)]
        );
        assert_eq!(p.items[1].value, 5);
        // Removal only takes collapsed (closing) items away.
        p.remove("a");
        assert_eq!(p.items.len(), 4);
        p.sync(vec![("b", 5), ("c", 3), ("d", 4)]);
        p.remove("a");
        assert_eq!(keys(&p), [("b", false), ("c", false), ("d", false)]);
    }
}

/// Held by the tests that start the application: they share its folder and
/// its look.
pub(crate) fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    tuxrgb_core::signal::lock(&ONE_AT_A_TIME)
}

/// The application driven through its messages, as a person would (4.3):
/// what the screenshots cannot show. Everything happens in the tests' own
/// folder (see `paths`), one scenario at a time.
mod scenario_tests {
    use super::*;
    use tuxrgb_core::effects::compose::{Base, Pattern, base_of, pattern_of};

    /// The application, and the runtime its tasks are made in (they are
    /// not run: each message's effect on the state is what is checked).
    fn boot() -> (App, tokio::runtime::Runtime) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let app = {
            let _inside = runtime.enter();
            App::boot().0
        };
        (app, runtime)
    }

    fn generated(app: &mut App, prompt: &str, replace: Option<u32>, variant: u64) {
        let result = crate::ai::generate(prompt, variant).map_err(|e| e.to_string());
        let _ = app.update(Message::AiGenerated {
            prompt: prompt.to_owned(),
            replace,
            result,
        });
    }

    #[test]
    fn an_ai_effect_from_creation_to_deletion() {
        let _one = one_at_a_time();
        let (mut app, runtime) = boot();
        let _inside = runtime.enter();
        crate::ai::install().unwrap();
        app.ai.installed = true;
        let kind = EffectKind::Composition;

        // "rouge statique qui respire": a red solid colour that breathes,
        // playing at once, named after the description.
        generated(&mut app, "rouge statique qui respire", None, 0);
        let id = app.config.active_ai.expect("the new effect plays");
        let made = app.active_ai().unwrap().clone();
        assert_eq!((made.kind, app.config.effect), (kind, kind));
        assert_eq!(base_of(&made.params), Base::Solid);
        assert_eq!(made.params.choice_label(kind, "motion"), "Respiration");
        let red = made.params.color(kind, "base_a");
        assert!(red.r > 200 && red.g < 80 && red.b < 80, "{red:?}");
        assert_eq!(made.name, "Rouge statique qui respire");
        assert_eq!(made.original.as_ref(), Some(&made.params));

        // A setting changed on the Effects page is read back and played.
        let _ = app.update(Message::SetParam(
            kind,
            "motion_speed",
            ParamValue::Number(2.0),
        ));
        assert_eq!(app.global_params(kind).number(kind, "motion_speed"), 2.0);
        assert_eq!(app.engine_params().number(kind, "motion_speed"), 2.0);
        assert_eq!(
            app.config.params.0.get(&kind),
            None,
            "the usual settings stay untouched"
        );
        // "Rétablir": what the AI made.
        let _ = app.update(Message::ResetParams(kind));
        assert_eq!(app.active_ai().unwrap().params, made.params);

        // Renamed, then another version of the same description: the name
        // stays, the new settings become the ones to go back to.
        let _ = app.update(Message::AiRename(id, "Mon rouge".into()));
        generated(&mut app, &made.prompt, Some(id), 1);
        let again = app.active_ai().unwrap();
        assert_eq!((again.id, again.name.as_str()), (id, "Mon rouge"));
        assert_eq!(again.original.as_ref(), Some(&again.params));

        // A second effect with a pattern, the newest first in the gallery.
        generated(
            &mut app,
            "des étoiles dorées sur une vague bleu nuit",
            None,
            0,
        );
        let second = app.config.active_ai.unwrap();
        assert_ne!(second, id);
        assert_eq!(app.config.ai_effects[0].id, second);
        let p = &app.active_ai().unwrap().params;
        assert_eq!(base_of(p), Base::Wave);
        assert_eq!(pattern_of(p, 1), Pattern::Stars);

        // A built-in effect: the AI effect no longer plays, its settings are
        // the usual ones again.
        let _ = app.update(Message::SelectEffect(EffectKind::Plasma));
        assert_eq!(app.config.active_ai, None);
        assert!(std::ptr::eq(
            app.global_params(EffectKind::Plasma),
            &raw const app.config.params
        ));

        // Deleted while playing (a composition only plays as an AI effect:
        // back to the rainbow wave), then brought back with "Annuler".
        let _ = app.update(Message::AiSelect(second));
        assert_eq!(app.config.effect, kind);
        let _ = app.update(Message::AiDelete(second));
        assert_eq!(app.config.ai_effects.len(), 1);
        assert_eq!(
            (app.config.active_ai, app.config.effect),
            (None, EffectKind::RainbowWave)
        );
        let _ = app.update(Message::AiUndoDelete);
        assert_eq!(app.config.ai_effects.len(), 2);
        assert_eq!(
            (app.config.active_ai, app.config.effect),
            (Some(second), kind)
        );

        // On a fan of its own: a copy, changed for that fan alone.
        let fan = tuxrgb_core::DeviceKey::new("Test", "Hub", "HID: /dev/hidraw9", "1");
        let _ = app.update(Message::SetOwnAi(fan.clone(), 0, 1, id));
        match app.config.lighting[&fan][&0].part(1) {
            PartLighting::Own { effect, params } => {
                assert_eq!(effect, kind);
                assert_eq!(base_of(&params), Base::Solid);
            }
            other => panic!("{other:?}"),
        }

        // The tray names it and ticks no built-in effect.
        let tray = app.tray_state();
        assert!(tray.ai);
        assert_eq!(tray.label, app.active_ai().unwrap().name);

        // Still (a solid colour, no motion, no pattern): drawn once, like
        // Static; breathing: animated.
        let _ = app.update(Message::AiSelect(id));
        assert!(app.effect_requirements().animated, "it breathes");
        let _ = app.update(Message::SetParam(
            kind,
            "motion",
            ParamValue::Choice("Aucune".into()),
        ));
        assert!(!app.effect_requirements().animated, "still");

        // The model switched off: the effects stay and keep playing.
        let _ = app.update(Message::AiDisable);
        assert_eq!(app.config.ai_effects.len(), 2);
        assert_eq!(app.config.active_ai, Some(id));

        // "Quoi de neuf" → "Essayer" (4.7): the "Pochette" effect, on the
        // Effects page; the AI effects stay.
        let _ = app.update(Message::WhatsNewDone(true));
        assert_eq!(app.page, Page::Effects);
        assert_eq!(app.config.effect, EffectKind::CoverArt);
        assert_eq!(app.config.active_ai, None);
        assert_eq!(app.config.ai_effects.len(), 2);
        assert_eq!(
            app.config.whats_new_seen.as_deref(),
            Some(crate::whats_new::version_key().as_str())
        );

        // Saved and read back as it is.
        let json = serde_json::to_string(&app.config).unwrap();
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back.ai_effects, app.config.ai_effects);
        assert_eq!(back.active_ai, app.config.active_ai);
        let _ = crate::ai::uninstall();
    }

    /// 4.5: the look changes live, hidden in a whole-window fade (the old
    /// look fades out first), the glass transparency eases instead of
    /// jumping, and every page builds in both looks, dark and light.
    #[test]
    fn the_look_changes_live_and_every_page_builds_in_both() {
        use crate::theme::glass;
        let _one = one_at_a_time();
        let (mut app, runtime) = boot();
        let _inside = runtime.enter();
        assert_eq!(app.config.appearance.style, UiStyle::Material);
        assert!(!glass::on());
        assert!((glass::transparency() - 0.5).abs() < 1e-6);

        // A window is open: the change waits for the fade-out.
        app.window = Some(window::Id::unique());
        let mut now = Instant::now();
        let _ = app.update(Message::Tick(now));
        let _ = app.update(Message::SetUiStyle(UiStyle::Glass));
        assert_eq!(app.config.appearance.style, UiStyle::Glass);
        assert!(!glass::on(), "the old look first fades out");
        assert!(app.transition.as_ref().is_some_and(|t| t.whole));
        assert!(app.is_animating());
        let mut flipped = None;
        for frame in 1..=200 {
            now += Duration::from_millis(16);
            let _ = app.update(Message::Tick(now));
            if flipped.is_none() && glass::on() {
                flipped = Some(frame);
            }
            if app.transition.is_none() {
                break;
            }
        }
        let flipped = flipped.expect("the look changed");
        assert!(flipped >= 2, "not before the old look has faded out");
        assert!(app.transition.is_none(), "the fade is over");
        assert!(app.glass_backdrop.is_some());

        // The transparency eases to the new setting.
        let _ = app.update(Message::SetGlassTransparency(1.0));
        assert!(app.is_animating());
        let mut between = false;
        for _ in 0..200 {
            now += Duration::from_millis(16);
            let _ = app.update(Message::Tick(now));
            let t = glass::transparency();
            between |= t > 0.55 && t < 0.95;
        }
        assert!(between, "eased, not jumped");
        assert!((glass::transparency() - 1.0).abs() < 0.01);
        assert!(!app.is_animating());

        // Every page and settings section builds in both looks.
        app.window = None;
        let id = window::Id::unique();
        for style in UiStyle::ALL {
            let _ = app.update(Message::SetUiStyle(style));
            assert_eq!(glass::on(), style == UiStyle::Glass);
            for theme in [ThemeMode::Dark, ThemeMode::Light, ThemeMode::Amoled] {
                app.config.appearance.theme = theme;
                app.retheme();
                for page in Page::ALL {
                    let _ = app.update(Message::Navigate(page));
                    let _ = app.view(id);
                }
                for section in [
                    SettingsSection::Appearance,
                    SettingsSection::LedColors,
                    SettingsSection::Hardware,
                    SettingsSection::Engine,
                    SettingsSection::Network,
                    SettingsSection::Startup,
                    SettingsSection::Performance,
                    SettingsSection::Updates,
                    SettingsSection::Ai,
                    SettingsSection::About,
                ] {
                    let _ = app.update(Message::OpenSettings(section));
                    let _ = app.view(id);
                }
                app.wizard = Some(Wizard::new(WizardStep::Welcome, false));
                let _ = app.view(id);
                app.wizard = None;
            }
        }
        // Back to Material (without a window: at once).
        let _ = app.update(Message::SetUiStyle(UiStyle::Material));
        assert!(!glass::on());
        glass::set_transparency(0.5);
    }

    /// A configuration of 4.4 (no look saved) opens in Material, with the
    /// glass transparency in the middle; a glass one is read back as such.
    #[test]
    fn configurations_without_a_look_open_in_material() {
        let old: Config = serde_json::from_str(r#"{"appearance": {"theme": "Dark"}}"#).unwrap();
        assert_eq!(old.appearance.style, UiStyle::Material);
        assert!((old.appearance.glass_transparency - 0.5).abs() < 1e-6);
        assert_eq!(old.appearance.theme, ThemeMode::Dark);
        let mut glass = Config::default();
        glass.appearance.style = UiStyle::Glass;
        glass.appearance.glass_transparency = 0.8;
        let back: Config = serde_json::from_str(&serde_json::to_string(&glass).unwrap()).unwrap();
        assert_eq!(back.appearance, glass.appearance);
    }

    /// A 4.2 user who had switched the AI on still has the 4.2 model's
    /// copy after the update: a model of the same format, with other
    /// outputs. It is replaced by the built-in model at the first creation,
    /// which makes a real composition.
    #[test]
    fn a_model_copy_left_by_an_older_version_is_replaced() {
        let _one = one_at_a_time();
        let path = &crate::paths::paths().ai_model;
        crate::ai::install().unwrap();
        let built_in = std::fs::read(path).unwrap();
        // Another model that reads fine (one weight changed).
        let mut older = built_in.clone();
        *older.last_mut().unwrap() ^= 0x55;
        crate::ai::Model::parse(&older).unwrap();
        std::fs::write(path, &older).unwrap();

        let (_, params) = crate::ai::generate("rouge statique qui respire", 0).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), built_in);
        assert_eq!(base_of(&params), Base::Solid);

        // Missing (deleted by hand while switched on): written again.
        std::fs::remove_file(path).unwrap();
        crate::ai::generate("pluie cyan sur un plasma violet", 0).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), built_in);
        let _ = crate::ai::uninstall();
    }

    /// The configuration of a 4.2 user (an AI effect over a built-in
    /// effect, playing) opens in 4.3 and keeps playing.
    #[test]
    fn a_configuration_of_4_2_opens_and_plays() {
        let _one = one_at_a_time();
        let file = &crate::paths::paths().config_file;
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            file,
            r##"{"effect":"Starfield","active_ai":3,"whats_new_seen":"4.2",
                "ai_effects":[{"id":3,"name":"Étoiles","prompt":"étoiles dorées",
                  "recipe":{"kind":"starfield","colors":[["gold","#ffaa14"],["amber","#ff8200"],
                    ["warm_white","#ffbe78"],["navy","#080e46"]],"speed":"slow","amount":"medium",
                    "size":"medium","direction":"auto","rainbow":false},
                  "kind":"Starfield","params":{"Starfield":{"star":"#ffaa14","background":"#080e46"}}}]}"##,
        )
        .unwrap();
        let config = Config::load();
        let _ = std::fs::remove_file(file);
        assert_eq!(config.effect, EffectKind::Starfield);
        assert_eq!(config.active_ai, Some(3));
        let ai = config.active_ai().unwrap();
        assert_eq!(ai.params.color(ai.kind, "star"), Rgb::new(255, 170, 20));
        assert!(ai.original.is_none());
        assert!(crate::whats_new::due(
            config.whats_new_seen.as_deref(),
            true
        ));
    }
}
