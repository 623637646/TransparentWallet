use sea_orm::entity::prelude::*;

/// Single-row table `app_mode`.
#[sea_orm::model]
#[derive(Debug, Clone, PartialEq, Eq, DeriveEntityModel, Default)]
#[sea_orm(table_name = "app_mode")]
pub struct Model {
    #[sea_orm(primary_key)]
    id: i32,
    pub(crate) app_mode: AppMode,
}

impl ActiveModelBehavior for ActiveModel {}

#[derive(Debug, Clone, PartialEq, Eq, EnumIter, DeriveActiveEnum, Default)]
#[sea_orm(
    rs_type = "String",
    db_type = "String(StringLen::None)",
    rename_all = "camelCase"
)]
pub enum AppMode {
    /// Mode not chosen yet — the onboarding flow is shown.
    #[default]
    Init,
    /// Offline key management and signing.
    ColdWallet,
    /// Online balance lookup, unsigned-tx creation and broadcast.
    HotWallet,
}
