use sea_orm::entity::prelude::*;
use strum_macros::Display;

/// Single-row table `localization`.
#[sea_orm::model]
#[derive(Debug, Clone, PartialEq, Eq, DeriveEntityModel, Default)]
#[sea_orm(table_name = "localization")]
pub struct Model {
    #[sea_orm(primary_key)]
    id: i32,
    /// `None` = follow the system language.
    pub(crate) language: Option<Language>,
}

impl ActiveModelBehavior for ActiveModel {}

#[derive(Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, Display)]
#[sea_orm(
    rs_type = "String",
    db_type = "String(StringLen::None)",
    rename_all = "camelCase"
)]
/// Languages the user can pick explicitly. `Display` yields the BCP-47 tag
/// used for Fluent lookup (`en-US`, `zh-CN`).
pub enum Language {
    #[strum(serialize = "en-US")]
    English,
    #[strum(serialize = "zh-CN")]
    Chinese,
}
