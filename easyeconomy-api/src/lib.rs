//! `easyeconomy-api` —— EasyEconomy 的稳定跨插件接口。
//!
//! 第三方插件依赖本 crate，即可通过
//! `context.get_service::<EconomyHandle>("easyeconomy")` 拿到经济服务句柄，
//! 调用发钱/扣钱/转账/查询能力。
//!
//! 金额一律 `i64`（[`Money`]），无小数；展示用 [`format_cn`] 转「万/亿/万亿」。

use std::any::Any;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use pumpkin::plugin::Payload;
use uuid::Uuid;

pub mod money;
pub use money::{ParseMoneyError, format_cn, format_cn_opts, parse_cn};

/// 金额类型：有符号 64 位整数，无小数。
pub type Money = i64;

/// 经济服务方法的统一返回 future。
///
/// 刻意用手写 `Pin<Box<dyn Future>>` 而非 `async-trait`：既不引入外部依赖，
/// 也与 pumpkin 自身的 `BoxFuture` 风格保持一致。
pub type EcoFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, EconomyError>> + Send + 'a>>;

/// 经济操作错误。
#[derive(Debug, Clone)]
pub enum EconomyError {
    /// 余额不足。
    Insufficient {
        /// 货币 key。
        currency: String,
        /// 需要的金额。
        need: Money,
        /// 实际持有。
        have: Money,
    },
    /// 金额非法（非正、超上限或解析失败）。
    InvalidAmount(String),
    /// 货币未定义。
    UnknownCurrency(String),
    /// 幂等命中：该 `request_id` 已处理过。
    DuplicateRequest,
    /// 底层数据库/内部错误。
    Internal(String),
}

impl std::fmt::Display for EconomyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Insufficient {
                currency,
                need,
                have,
            } => write!(f, "余额不足（{currency}）：需要 {need}，仅有 {have}"),
            Self::InvalidAmount(m) => write!(f, "金额非法：{m}"),
            Self::UnknownCurrency(c) => write!(f, "未知货币：{c}"),
            Self::DuplicateRequest => write!(f, "重复请求（幂等命中）"),
            Self::Internal(m) => write!(f, "内部错误：{m}"),
        }
    }
}

impl std::error::Error for EconomyError {}

/// 一次余额变更的上下文：操作类型、操作者、原因、幂等键。
#[derive(Debug, Clone)]
pub struct TxMeta {
    /// 操作类型：give/take/set/pay/giveall/random/migrate。
    pub op: String,
    /// 操作者 UUID（GM 或转账发起人）；控制台为 `None`。
    pub actor: Option<Uuid>,
    /// 可读原因，写入流水。
    pub reason: String,
    /// 幂等键；`None` 表示不做幂等去重。
    pub request_id: Option<String>,
}

impl TxMeta {
    /// 构造一次操作的上下文，自动生成随机 `request_id`。
    #[must_use]
    pub fn new(op: impl Into<String>, actor: Option<Uuid>, reason: impl Into<String>) -> Self {
        Self {
            op: op.into(),
            actor,
            reason: reason.into(),
            request_id: Some(Uuid::new_v4().to_string()),
        }
    }
}

/// 经济服务的稳定接口。本插件实现它，第三方经 [`EconomyHandle`] 调用。
pub trait EconomyService: Send + Sync {
    /// 查询某玩家某货币余额（无记录视为 0）。
    fn balance<'a>(&'a self, player: Uuid, currency: &'a str) -> EcoFuture<'a, Money>;
    /// 查询某玩家全部货币余额 `(currency, balance)`。
    fn balances(&self, player: Uuid) -> EcoFuture<'_, Vec<(String, Money)>>;
    /// 发放（增加）余额，返回变更后余额。
    fn deposit<'a>(
        &'a self,
        player: Uuid,
        currency: &'a str,
        amount: Money,
        meta: TxMeta,
    ) -> EcoFuture<'a, Money>;
    /// 扣除余额，余额不足返回 [`EconomyError::Insufficient`]。
    fn withdraw<'a>(
        &'a self,
        player: Uuid,
        currency: &'a str,
        amount: Money,
        meta: TxMeta,
    ) -> EcoFuture<'a, Money>;
    /// 设置（覆盖）余额为绝对值，返回变更后余额。
    fn set<'a>(
        &'a self,
        player: Uuid,
        currency: &'a str,
        amount: Money,
        meta: TxMeta,
    ) -> EcoFuture<'a, Money>;
    /// 转账，返回 `(付款方余额, 收款方余额)`。
    fn transfer<'a>(
        &'a self,
        from: Uuid,
        to: Uuid,
        currency: &'a str,
        amount: Money,
        meta: TxMeta,
    ) -> EcoFuture<'a, (Money, Money)>;
}

/// 跨插件句柄：`register_service` 存入、`get_service` 取回的具体类型。
///
/// 手写 [`Payload`]（不能用 `#[derive(Event)]`，它只在 pumpkin crate 内解析）；
/// `get_name` 返回全局唯一命名空间名，避免与其他插件的类型撞名导致的 UB。
pub struct EconomyHandle(Arc<dyn EconomyService>);

impl EconomyHandle {
    /// 包装一个经济服务实现。
    #[must_use]
    pub fn new(service: Arc<dyn EconomyService>) -> Self {
        Self(service)
    }

    /// 取内部服务，用于调用发钱/扣钱/转账/查询。
    #[must_use]
    pub fn service(&self) -> &Arc<dyn EconomyService> {
        &self.0
    }
}

impl Payload for EconomyHandle {
    fn get_name_static() -> &'static str {
        "ember.easyeconomy.EconomyHandle"
    }

    fn get_name(&self) -> &'static str {
        "ember.easyeconomy.EconomyHandle"
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
