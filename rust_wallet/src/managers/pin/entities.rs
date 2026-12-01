use sea_orm::entity::prelude::*;

/// Single-row table `pin`.
#[sea_orm::model]
#[derive(Debug, Clone, PartialEq, Eq, DeriveEntityModel, Default)]
#[sea_orm(table_name = "pin")]
pub struct Model {
    #[sea_orm(primary_key)]
    id: i32,
    /// Serialized `SecretContext`; `None` = no PIN set yet.
    pub(crate) secret_context_data: Option<Vec<u8>>,
}

impl ActiveModelBehavior for ActiveModel {}
