//! MySQL 数据层：连接池、建表，以及每一条写路径的原子 SQL。
//!
//! 真相 100% 在 MySQL。多服共享同库：扣款走条件 `UPDATE ... WHERE balance >= ?`
//! 判 `rows_affected`，InnoDB 行锁在单语句内串行化并发；转账/发放/流水在一个事务里提交。

use std::time::Duration;

use easyeconomy_api::{EconomyError, Money, TxMeta};
use sqlx::mysql::{MySqlConnection, MySqlPool, MySqlPoolOptions};

const CREATE_BALANCE: &str = "CREATE TABLE IF NOT EXISTS easyeconomy_balance (
  uuid CHAR(36) NOT NULL,
  currency VARCHAR(32) NOT NULL,
  balance BIGINT NOT NULL DEFAULT 0,
  updated_at BIGINT NOT NULL DEFAULT 0,
  PRIMARY KEY (uuid, currency),
  KEY idx_currency (currency)
)";

const CREATE_LEDGER: &str = "CREATE TABLE IF NOT EXISTS easyeconomy_ledger (
  id BIGINT NOT NULL AUTO_INCREMENT,
  ts BIGINT NOT NULL,
  op VARCHAR(16) NOT NULL,
  actor_uuid CHAR(36) NULL,
  from_uuid CHAR(36) NULL,
  to_uuid CHAR(36) NULL,
  currency VARCHAR(32) NOT NULL,
  amount BIGINT NOT NULL,
  balance_after BIGINT NULL,
  reason VARCHAR(255) NULL,
  request_id VARCHAR(64) NULL,
  PRIMARY KEY (id),
  UNIQUE KEY uk_request (request_id),
  KEY idx_to (to_uuid, ts),
  KEY idx_from (from_uuid, ts)
)";

const CREATE_KNOWN: &str = "CREATE TABLE IF NOT EXISTS easyeconomy_known_players (
  uuid CHAR(36) NOT NULL,
  last_name VARCHAR(32) NOT NULL,
  first_seen BIGINT NOT NULL,
  last_seen BIGINT NOT NULL,
  PRIMARY KEY (uuid),
  KEY idx_name (last_name)
)";

const SELECT_BALANCE: &str =
    "SELECT balance FROM easyeconomy_balance WHERE uuid = ? AND currency = ?";
const SELECT_ALL: &str = "SELECT currency, balance FROM easyeconomy_balance WHERE uuid = ?";

/// 发放/入账：懒建行 + LEAST 裁顶到上限，`?` 依次为 uuid,currency,amount,now,cap。
const UPSERT_ADD: &str = "INSERT INTO easyeconomy_balance (uuid, currency, balance, updated_at)
  VALUES (?, ?, ?, ?)
  ON DUPLICATE KEY UPDATE balance = LEAST(balance + VALUES(balance), ?), updated_at = VALUES(updated_at)";

/// 设置绝对值：`?` 依次为 uuid,currency,value,now。
const UPSERT_SET: &str = "INSERT INTO easyeconomy_balance (uuid, currency, balance, updated_at)
  VALUES (?, ?, ?, ?)
  ON DUPLICATE KEY UPDATE balance = VALUES(balance), updated_at = VALUES(updated_at)";

/// 原子扣款：`?` 依次为 amount,now,uuid,currency,amount；`rows_affected == 1` 即成功。
const WITHDRAW: &str = "UPDATE easyeconomy_balance SET balance = balance - ?, updated_at = ?
  WHERE uuid = ? AND currency = ? AND balance >= ?";

const INSERT_LEDGER: &str = "INSERT INTO easyeconomy_ledger
  (ts, op, actor_uuid, from_uuid, to_uuid, currency, amount, balance_after, reason, request_id)
  VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)";

const UPSERT_KNOWN: &str = "INSERT INTO easyeconomy_known_players (uuid, last_name, first_seen, last_seen)
  VALUES (?, ?, ?, ?)
  ON DUPLICATE KEY UPDATE last_name = VALUES(last_name), last_seen = VALUES(last_seen)";

/// 经济数据访问层。
pub struct Db {
    pool: MySqlPool,
    cap: Money,
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// MySQL 错误码 1062 = 唯一键冲突（幂等键撞车）→ 幂等命中；其余归为内部错误。
fn map_db_err(e: &sqlx::Error) -> EconomyError {
    let is_duplicate = e
        .as_database_error()
        .and_then(|d| d.code())
        .as_deref()
        == Some("1062");
    if is_duplicate {
        EconomyError::DuplicateRequest
    } else {
        EconomyError::Internal(e.to_string())
    }
}

async fn read_balance(
    conn: &mut MySqlConnection,
    uuid: &str,
    currency: &str,
) -> Result<Money, EconomyError> {
    let row: Option<(i64,)> = sqlx::query_as(SELECT_BALANCE)
        .bind(uuid)
        .bind(currency)
        .fetch_optional(conn)
        .await
        .map_err(|e| map_db_err(&e))?;
    Ok(row.map_or(0, |(b,)| b))
}

#[allow(clippy::too_many_arguments)]
async fn write_ledger(
    conn: &mut MySqlConnection,
    meta: &TxMeta,
    from: Option<&str>,
    to: Option<&str>,
    currency: &str,
    amount: Money,
    balance_after: Option<Money>,
) -> Result<(), EconomyError> {
    let actor = meta.actor.map(|u| u.to_string());
    sqlx::query(INSERT_LEDGER)
        .bind(now_millis())
        .bind(&meta.op)
        .bind(actor.as_deref())
        .bind(from)
        .bind(to)
        .bind(currency)
        .bind(amount)
        .bind(balance_after)
        .bind(&meta.reason)
        .bind(meta.request_id.as_deref())
        .execute(conn)
        .await
        .map_err(|e| map_db_err(&e))?;
    Ok(())
}

impl Db {
    /// 建池（含 acquire 超时）并建表；坏 DSN / 不可达数据库在此响亮失败。
    ///
    /// # Errors
    /// 连接或建表失败时返回错误字符串。
    pub async fn connect(
        url: &str,
        cap: Money,
        max_connections: u32,
        acquire_timeout_secs: u64,
    ) -> Result<Self, String> {
        let pool = MySqlPoolOptions::new()
            .max_connections(max_connections)
            .acquire_timeout(Duration::from_secs(acquire_timeout_secs))
            .connect(url)
            .await
            .map_err(|e| format!("连接 MySQL 失败: {e}"))?;
        let db = Self { pool, cap };
        db.ensure_tables()
            .await
            .map_err(|e| format!("建表失败: {e}"))?;
        Ok(db)
    }

    async fn ensure_tables(&self) -> Result<(), sqlx::Error> {
        sqlx::query(CREATE_BALANCE).execute(&self.pool).await?;
        sqlx::query(CREATE_LEDGER).execute(&self.pool).await?;
        sqlx::query(CREATE_KNOWN).execute(&self.pool).await?;
        Ok(())
    }

    /// 查询余额（无记录视为 0）。
    pub async fn balance(&self, uuid: &str, currency: &str) -> Result<Money, EconomyError> {
        let row: Option<(i64,)> = sqlx::query_as(SELECT_BALANCE)
            .bind(uuid)
            .bind(currency)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| map_db_err(&e))?;
        Ok(row.map_or(0, |(b,)| b))
    }

    /// 查询某玩家全部货币余额。
    pub async fn balances(&self, uuid: &str) -> Result<Vec<(String, Money)>, EconomyError> {
        let rows: Vec<(String, i64)> = sqlx::query_as(SELECT_ALL)
            .bind(uuid)
            .fetch_all(&self.pool)
            .await
            .map_err(|e| map_db_err(&e))?;
        Ok(rows)
    }

    /// 发放：懒建行 UPSERT + 裁顶，同事务写流水，返回新余额。
    pub async fn deposit(
        &self,
        uuid: &str,
        currency: &str,
        amount: Money,
        meta: &TxMeta,
    ) -> Result<Money, EconomyError> {
        let now = now_millis();
        let mut tx = self.pool.begin().await.map_err(|e| map_db_err(&e))?;

        sqlx::query(UPSERT_ADD)
            .bind(uuid)
            .bind(currency)
            .bind(amount)
            .bind(now)
            .bind(self.cap)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_db_err(&e))?;

        let new_balance = read_balance(&mut tx, uuid, currency).await?;
        write_ledger(
            &mut tx,
            meta,
            None,
            Some(uuid),
            currency,
            amount,
            Some(new_balance),
        )
        .await?;

        tx.commit().await.map_err(|e| map_db_err(&e))?;
        Ok(new_balance)
    }

    /// 扣款：原子条件更新，`rows_affected != 1` 视为余额不足；同事务写流水，返回新余额。
    pub async fn withdraw(
        &self,
        uuid: &str,
        currency: &str,
        amount: Money,
        meta: &TxMeta,
    ) -> Result<Money, EconomyError> {
        let now = now_millis();
        let mut tx = self.pool.begin().await.map_err(|e| map_db_err(&e))?;

        let res = sqlx::query(WITHDRAW)
            .bind(amount)
            .bind(now)
            .bind(uuid)
            .bind(currency)
            .bind(amount)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_db_err(&e))?;

        if res.rows_affected() != 1 {
            let have = read_balance(&mut tx, uuid, currency).await?;
            // 不 commit，事务在 drop 时回滚。
            return Err(EconomyError::Insufficient {
                currency: currency.to_string(),
                need: amount,
                have,
            });
        }

        let new_balance = read_balance(&mut tx, uuid, currency).await?;
        write_ledger(
            &mut tx,
            meta,
            Some(uuid),
            None,
            currency,
            amount,
            Some(new_balance),
        )
        .await?;

        tx.commit().await.map_err(|e| map_db_err(&e))?;
        Ok(new_balance)
    }

    /// 设置绝对值（`value` 由 service 预先夹到 `[0, cap]`），返回新余额。
    pub async fn set(
        &self,
        uuid: &str,
        currency: &str,
        value: Money,
        meta: &TxMeta,
    ) -> Result<Money, EconomyError> {
        let now = now_millis();
        let mut tx = self.pool.begin().await.map_err(|e| map_db_err(&e))?;

        sqlx::query(UPSERT_SET)
            .bind(uuid)
            .bind(currency)
            .bind(value)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_db_err(&e))?;

        write_ledger(
            &mut tx,
            meta,
            None,
            Some(uuid),
            currency,
            value,
            Some(value),
        )
        .await?;

        tx.commit().await.map_err(|e| map_db_err(&e))?;
        Ok(value)
    }

    /// 转账：单事务内条件扣付款方 + 入账收款方 + 写流水，返回 `(付款方余额, 收款方余额)`。
    pub async fn transfer(
        &self,
        from: &str,
        to: &str,
        currency: &str,
        amount: Money,
        meta: &TxMeta,
    ) -> Result<(Money, Money), EconomyError> {
        let now = now_millis();
        let mut tx = self.pool.begin().await.map_err(|e| map_db_err(&e))?;

        let res = sqlx::query(WITHDRAW)
            .bind(amount)
            .bind(now)
            .bind(from)
            .bind(currency)
            .bind(amount)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_db_err(&e))?;

        if res.rows_affected() != 1 {
            let have = read_balance(&mut tx, from, currency).await?;
            return Err(EconomyError::Insufficient {
                currency: currency.to_string(),
                need: amount,
                have,
            });
        }

        sqlx::query(UPSERT_ADD)
            .bind(to)
            .bind(currency)
            .bind(amount)
            .bind(now)
            .bind(self.cap)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_db_err(&e))?;

        let new_from = read_balance(&mut tx, from, currency).await?;
        let new_to = read_balance(&mut tx, to, currency).await?;

        // pay 涉两账户，balance_after 置 NULL。
        write_ledger(&mut tx, meta, Some(from), Some(to), currency, amount, None).await?;

        tx.commit().await.map_err(|e| map_db_err(&e))?;
        Ok((new_from, new_to))
    }

    /// 进服时记录玩家（改名史 / giveall 全集）。
    pub async fn upsert_known_player(&self, uuid: &str, name: &str) -> Result<(), EconomyError> {
        let now = now_millis();
        sqlx::query(UPSERT_KNOWN)
            .bind(uuid)
            .bind(name)
            .bind(now)
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(|e| map_db_err(&e))?;
        Ok(())
    }
}
