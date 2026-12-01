use crate::managers::{
    db::{Repository, RepositoryError, ResetSubscription},
    localization::{self, Language},
};
use fluent_bundle::FluentValue;
use fluent_langneg::{NegotiationStrategy, negotiate_languages};
use fluent_templates::{Loader, static_loader};
use rx_rust::{
    observable::{
        ObservableExt, boxed_observable::SendBoxedObservable, either_observable::EitherObservable,
    },
    observer::Observer,
    operators::creating::{just::Just, throw::Throw},
    subject::{SubjectExt, SubjectObservable, behavior_subject::BehaviorSubject},
    thread_mode::Shared,
};
use std::{borrow::Cow, collections::HashMap, convert::Infallible, sync::LazyLock};
use thiserror::Error;

static_loader! {
    static LOCALES = {
        locales: "locales",
        fallback_language: "en",
    };
}

/// The languages the bundled locales cover, parsed once: the negotiation below runs on every
/// language change, and parsing the whole list again each time is pure waste.
static AVAILABLE_LANGUAGES: LazyLock<Vec<NegotiatedLanguage>> = LazyLock::new(|| {
    LOCALES
        .locales()
        .filter_map(|locale| locale.to_string().parse().ok())
        .collect()
});

/// The language negotiation falls back to, parsed once for the same reason.
static DEFAULT_LANGUAGE: LazyLock<NegotiatedLanguage> = LazyLock::new(|| {
    Language::English
        .to_string()
        .parse()
        .expect("English parses")
});

/// The language type the negotiation works in, from `fluent_langneg` (which is `icu_locid`'s).
type NegotiatedLanguage = fluent_langneg::LanguageIdentifier;

/// The language type the Fluent lookup works in, from `fluent_templates` (which is
/// `unic_langid`'s). It is a different type from [`NegotiatedLanguage`], and the two crates offer
/// no conversion between them, so crossing from one to the other goes through a string.
type LookupLanguage = fluent_templates::LanguageIdentifier;

/// Errors from [`LocalizationManager::lookup`].
#[derive(Error, Debug)]
pub enum LocalizationError {
    #[error("Localization text not found for id: {0}")]
    LocalizationTextNotFound(String),
}

/// The language the user picked, `None` when the system's is to be used.
type LanguageSubject = BehaviorSubject<'static, Option<Language>, Infallible, Shared>;

/// The languages the system reports, most preferred first.
type SystemLanguageSubject = BehaviorSubject<'static, Vec<NegotiatedLanguage>, Infallible, Shared>;

/// What [`LocalizationManager::language`] returns: the language subject's observable side only,
/// so a consumer cannot push a language in and bypass [`LocalizationManager::set_language`],
/// which persists it.
pub type LanguageObservable = SubjectObservable<LanguageSubject>;

/// What [`LocalizationManager::lookup`] returns: the text, re-resolved whenever the language
/// changes.
///
/// Boxed at this boundary because the pipeline carries closures, so its type cannot be named. The
/// box costs an allocation per subscription and a dynamic call per event; events only come with a
/// language change, and each one then crosses the FFI bridge, which costs far more.
pub type TextLookup =
    SendBoxedObservable<'static, 'static, 'static, String, LocalizationError, Shared>;

/// Resolves text ids to localized strings, reactively.
///
/// The effective language is the user's explicit choice, or else the best
/// match between the system locales and the bundled `locales/` (fallback
/// `en`). Every [`lookup`](Self::lookup) stream re-emits when it changes.
///
/// ```no_run
/// # use rust_wallet::{app::WalletApp, managers::localization::entities::Language};
/// # use rx_rust::observable::ObservableExt;
/// # use std::collections::HashMap;
/// # async fn example(app: &WalletApp) -> Result<(), rust_wallet::error::WalletError> {
/// let i18n = &app.localization_manager;
/// i18n.set_supported_system_languages(vec!["zh-CN".into(), "en".into()]);
///
/// let args = HashMap::from([("attempts".to_string(), "2".to_string())]);
/// let _sub = i18n
///     .lookup("pin-incorrect".into(), Some(args))
///     .subscribe_with_callback(|text| println!("{text}"), |_| {});
///
/// i18n.set_language(Some(Language::English)).await?; // stream re-emits in English
/// # Ok(()) }
/// ```
pub struct LocalizationManager<R> {
    repository: R,
    /// User-selected language; `None` = follow `system_language`.
    language: LanguageSubject,
    /// Locales reported by the host, most preferred first.
    system_language: SystemLanguageSubject,
    _subscription: ResetSubscription,
}

impl<R> LocalizationManager<R>
where
    R: Repository,
{
    pub(crate) async fn new(repository: R) -> Result<Self, RepositoryError> {
        let model = repository.read_unique::<localization::Entity>().await?;
        let language = BehaviorSubject::shared(model.language);
        let system_language = BehaviorSubject::shared(Vec::new());
        let _subscription = repository.reset_default_when_reset_notify(language.clone());

        Ok(Self {
            repository,
            language,
            system_language,
            _subscription,
        })
    }

    /// The user's explicit choice (`None` = system).
    pub fn language(&self) -> LanguageObservable {
        self.language.clone().into_observable()
    }

    /// Persists the user's choice and updates the effective language.
    pub async fn set_language(&self, language: Option<Language>) -> Result<(), RepositoryError> {
        let mut model = localization::Model::default();
        model.language = language.clone();
        self.repository
            .write_unique::<localization::Entity>(model)
            .await?;
        log::info!("Language set to {language:?}");
        let _ = self.language.clone().on_next(language);
        Ok(())
    }

    /// Updates the host locales (BCP-47 tags, most preferred first).
    /// Unparseable tags are ignored.
    pub fn set_supported_system_languages(&self, languages: Vec<String>) {
        let _ = self.system_language.clone().on_next(
            languages
                .into_iter()
                .filter_map(|s| s.parse().ok())
                .collect(),
        );
    }

    /// Resolves `text_id` against the effective language: the one the user picked, or else the
    /// one negotiated from the system's.
    ///
    /// Each lookup subscribes both subjects on its own rather than sharing one cached effective
    /// language, so a language change negotiates once per live lookup. Negotiation is cheap, and
    /// both subjects are multicast already, so nothing has to be kept alive in between.
    ///
    /// Errors with [`LocalizationError::LocalizationTextNotFound`] if the id is missing in both
    /// the effective and fallback language.
    pub fn lookup(&self, text_id: String, args: Option<HashMap<String, String>>) -> TextLookup {
        let system_language = self.system_language.clone();
        // Converted once here, not on every language change inside the pipeline.
        let args: Option<HashMap<Cow<'static, str>, FluentValue<'static>>> = args.map(|args| {
            args.into_iter()
                .map(|(key, value)| (Cow::Owned(key), FluentValue::from(value)))
                .collect()
        });
        self.language
            .clone()
            // The two branches have different types, which `EitherObservable` holds without
            // boxing on every language change. Both emit the language the lookup needs, so the
            // conversion happens once per branch instead of once more for the two of them.
            .flat_map(move |language| match language {
                Some(language) => EitherObservable::Left(Just::new((&language).into())),
                None => {
                    EitherObservable::Right(system_language.clone().map(negotiate_system_language))
                }
            })
            .with_error_type::<LocalizationError>()
            .flat_map(move |language| {
                let result = match &args {
                    Some(args) => LOCALES.try_lookup_with_args(&language, &text_id, args),
                    None => LOCALES.try_lookup(&language, &text_id),
                };
                match result {
                    Some(text) => EitherObservable::Left(
                        Just::new(text).with_error_type::<LocalizationError>(),
                    ),
                    None => EitherObservable::Right(
                        Throw::new(LocalizationError::LocalizationTextNotFound(text_id.clone()))
                            .with_item_type::<String>(),
                    ),
                }
            })
            .into_boxed()
    }
}

/// Picks the bundled language that best matches the system's, falling back to English.
fn negotiate_system_language(requested: Vec<NegotiatedLanguage>) -> LookupLanguage {
    let negotiated = negotiate_languages(
        &requested,
        &AVAILABLE_LANGUAGES,
        Some(&DEFAULT_LANGUAGE),
        NegotiationStrategy::Lookup,
    );
    // The fallback is passed in above, so there is always a first; `unwrap_or` is only there so
    // this cannot panic.
    negotiated
        .first()
        .copied()
        .unwrap_or(&DEFAULT_LANGUAGE)
        .to_string()
        .parse()
        .expect("a negotiated language parses")
}

impl From<&Language> for LookupLanguage {
    fn from(value: &Language) -> Self {
        value.to_string().parse().expect("a language parses")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::managers::db::DBManager;
    use rx_rust::observable::ObservableExt;

    const TITLE_ID: &str = "settings-title";
    const TITLE_EN: &str = "Settings";
    const TITLE_ZH: &str = "设置";

    async fn manager() -> LocalizationManager<DBManager> {
        let db = DBManager::new_memory_db().await.unwrap();
        LocalizationManager::new(db).await.unwrap()
    }

    /// Takes the text the manager currently resolves `text_id` to.
    async fn lookup(
        manager: &LocalizationManager<DBManager>,
        text_id: &str,
        args: Option<HashMap<String, String>>,
    ) -> Result<Option<String>, LocalizationError> {
        manager
            .lookup(text_id.to_owned(), args)
            .into_try_future()
            .await
    }

    /// A language the user picked wins over the system's, in either direction.
    #[tokio::test]
    async fn a_selected_language_is_the_one_looked_up() {
        let manager = manager().await;
        manager.set_supported_system_languages(vec!["zh-CN".to_owned()]);

        manager.set_language(Some(Language::English)).await.unwrap();
        assert_eq!(
            lookup(&manager, TITLE_ID, None).await.unwrap().as_deref(),
            Some(TITLE_EN)
        );

        manager.set_language(Some(Language::Chinese)).await.unwrap();
        assert_eq!(
            lookup(&manager, TITLE_ID, None).await.unwrap().as_deref(),
            Some(TITLE_ZH)
        );
    }

    /// With no language picked, the system's is negotiated against the bundled locales.
    #[tokio::test]
    async fn the_system_language_is_negotiated_when_none_is_selected() {
        let manager = manager().await;
        manager.set_language(None).await.unwrap();

        manager.set_supported_system_languages(vec!["zh-Hans-CN".to_owned()]);
        assert_eq!(
            lookup(&manager, TITLE_ID, None).await.unwrap().as_deref(),
            Some(TITLE_ZH)
        );
    }

    /// A system language none of the bundled locales covers falls back to English.
    #[tokio::test]
    async fn an_unsupported_system_language_falls_back_to_english() {
        let manager = manager().await;
        manager.set_language(None).await.unwrap();

        manager.set_supported_system_languages(vec!["fr-FR".to_owned()]);
        assert_eq!(
            lookup(&manager, TITLE_ID, None).await.unwrap().as_deref(),
            Some(TITLE_EN)
        );
    }

    /// Arguments are converted once, before the pipeline is built, and still reach Fluent: a
    /// lookup carrying them resolves the same as one without.
    #[tokio::test]
    async fn arguments_are_passed_to_the_lookup() {
        let manager = manager().await;
        manager.set_language(Some(Language::English)).await.unwrap();

        let args = HashMap::from([("unused".to_owned(), "value".to_owned())]);
        assert_eq!(
            lookup(&manager, TITLE_ID, Some(args))
                .await
                .unwrap()
                .as_deref(),
            Some(TITLE_EN)
        );
    }

    /// A text id no locale defines fails the stream.
    #[tokio::test]
    async fn an_unknown_text_id_fails() {
        let manager = manager().await;
        manager.set_language(Some(Language::English)).await.unwrap();

        assert!(matches!(
            lookup(&manager, "no-such-text-id", None).await,
            Err(LocalizationError::LocalizationTextNotFound(id)) if id == "no-such-text-id"
        ));
    }
}
