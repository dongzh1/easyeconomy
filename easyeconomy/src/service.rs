//! [`EconomyService`] 的实现：校验（金额>0、夹取上限）后编排 [`Db`] 的原子操作。

use std::sync::Arc;

use easyeconomy_api::{EconomyError, EconomyService, EcoFuture, Money, TxMeta};
use uuid::Uuid;

use crate::db::Db;

/// 经济服务实现，持有数据层与金额上限。
pub struct EconomyServiceImpl {
    db: Arc<Db>,
    cap: Money,
}

impl EconomyServiceImpl {
    /// 新建服务实现。
    #[must_use]
    pub fn new(db: Arc<Db>, cap: Money) -> Self {
        Self { db, cap }
    }
}

impl EconomyService for EconomyServiceImpl {
    fn balance<'a>(&'a self, player: Uuid, currency: &'a str) -> EcoFuture<'a, Money> {
        Box::pin(async move { self.db.balance(&player.to_string(), currency).await })
    }

    fn balances(&self, player: Uuid) -> EcoFuture<'_, Vec<(String, Money)>> {
        Box::pin(async move { self.db.balances(&player.to_string()).await })
    }

    fn deposit<'a>(
        &'a self,
        player: Uuid,
        currency: &'a str,
        amount: Money,
        meta: TxMeta,
    ) -> EcoFuture<'a, Money> {
        Box::pin(async move {
            if amount <= 0 {
                return Err(EconomyError::InvalidAmount(format!(
                    "发放金额必须为正：{amount}"
                )));
            }
            if amount > self.cap {
                return Err(EconomyError::InvalidAmount(format!(
                    "单笔金额 {amount} 超过上限 {}",
                    self.cap
                )));
            }
            self.db
                .deposit(&player.to_string(), currency, amount, &meta)
                .await
        })
    }

    fn withdraw<'a>(
        &'a self,
        player: Uuid,
        currency: &'a str,
        amount: Money,
        meta: TxMeta,
    ) -> EcoFuture<'a, Money> {
        Box::pin(async move {
            if amount <= 0 {
                return Err(EconomyError::InvalidAmount(format!(
                    "扣除金额必须为正：{amount}"
                )));
            }
            self.db
                .withdraw(&player.to_string(), currency, amount, &meta)
                .await
        })
    }

    fn set<'a>(
        &'a self,
        player: Uuid,
        currency: &'a str,
        amount: Money,
        meta: TxMeta,
    ) -> EcoFuture<'a, Money> {
        Box::pin(async move {
            if amount < 0 {
                return Err(EconomyError::InvalidAmount(format!(
                    "余额不能设为负数：{amount}"
                )));
            }
            let value = amount.min(self.cap);
            self.db
                .set(&player.to_string(), currency, value, &meta)
                .await
        })
    }

    fn transfer<'a>(
        &'a self,
        from: Uuid,
        to: Uuid,
        currency: &'a str,
        amount: Money,
        meta: TxMeta,
    ) -> EcoFuture<'a, (Money, Money)> {
        Box::pin(async move {
            if amount <= 0 {
                return Err(EconomyError::InvalidAmount(format!(
                    "转账金额必须为正：{amount}"
                )));
            }
            self.db
                .transfer(
                    &from.to_string(),
                    &to.to_string(),
                    currency,
                    amount,
                    &meta,
                )
                .await
        })
    }
}
