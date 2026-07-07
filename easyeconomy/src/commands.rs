//! `/eco`（别名 `/money`、`/economy`）命令树与执行器。
//!
//! 树根权限 `easyeconomy:command.use`（默认 Allow，人人可用）守 balance/pay；
//! give/take/set/random 在 executor 内二次校验 `easyeconomy:command.admin`（默认 OP4）。

use std::collections::HashMap;
use std::sync::Arc;

use easyeconomy_api::{EconomyService, TxMeta, format_cn, parse_cn};
use pumpkin::command::args::players::PlayersArgumentConsumer;
use pumpkin::command::args::simple::SimpleArgConsumer;
use pumpkin::command::args::{ConsumedArgs, FindArg};
use pumpkin::command::tree::CommandTree;
use pumpkin::command::tree::builder::{NonLeafNodeBuilder, argument, literal};
use pumpkin::command::{CommandExecutor, CommandResult, CommandSender};
use pumpkin::server::Server;
use pumpkin_util::text::{TextComponent, color::NamedColor};
use rand::Rng;

use crate::args::CurrencyArg;
use crate::config::Config;

const DESCRIPTION: &str = "EasyEconomy: 多货币经济。";
const PERM_ADMIN: &str = "easyeconomy:command.admin";

const ARG_PLAYERS: &str = "player";
const ARG_CURRENCY: &str = "currency";
const ARG_AMOUNT: &str = "amount";
const ARG_MIN: &str = "min";
const ARG_MAX: &str = "max";

fn err_text(msg: impl Into<String>) -> TextComponent {
    TextComponent::text(msg.into()).color_named(NamedColor::Red)
}
fn ok_text(msg: impl Into<String>) -> TextComponent {
    TextComponent::text(msg.into()).color_named(NamedColor::Green)
}
fn info_text(msg: impl Into<String>) -> TextComponent {
    TextComponent::text(msg.into()).color_named(NamedColor::Yellow)
}

/// 把 `(currency, balance)` 列表按配置货币顺序渲染成多行文本。
fn render_balances(config: &Config, title: &str, rows: &[(String, i64)]) -> TextComponent {
    let map: HashMap<&str, i64> = rows.iter().map(|(c, b)| (c.as_str(), *b)).collect();
    let mut lines = vec![format!("{title}：")];
    for c in &config.currencies {
        let bal = map.get(c.key.as_str()).copied().unwrap_or(0);
        lines.push(format!("  {} {}: {}", c.symbol, c.display_name, format_cn(bal)));
    }
    info_text(lines.join("\n"))
}

#[derive(Clone, Copy)]
enum AdminOp {
    Give,
    Take,
    Set,
}

impl AdminOp {
    const fn tag(self) -> &'static str {
        match self {
            Self::Give => "give",
            Self::Take => "take",
            Self::Set => "set",
        }
    }
}

/// give / take / set：管理员对目标玩家增 / 减 / 设某货币。
struct AdminExecutor {
    service: Arc<dyn EconomyService>,
    config: Arc<Config>,
    op: AdminOp,
}

impl CommandExecutor for AdminExecutor {
    fn execute<'a>(
        &'a self,
        sender: &'a CommandSender,
        server: &'a Server,
        args: &'a ConsumedArgs<'a>,
    ) -> CommandResult<'a> {
        Box::pin(async move {
            if !sender.has_permission(server, PERM_ADMIN).await {
                sender.send_message(err_text("你没有权限执行该操作")).await;
                return Ok(0);
            }

            let targets = PlayersArgumentConsumer::find_arg(args, ARG_PLAYERS)?;
            let currency = CurrencyArg::find_arg(args, ARG_CURRENCY)?;
            let amount_raw = SimpleArgConsumer::find_arg(args, ARG_AMOUNT)?;

            let Some(cdef) = self.config.find_currency(currency) else {
                sender
                    .send_message(err_text(format!("未知货币：{currency}")))
                    .await;
                return Ok(0);
            };
            let amount = match parse_cn(amount_raw) {
                Ok(a) => a,
                Err(e) => {
                    sender
                        .send_message(err_text(format!("金额无效：{e}")))
                        .await;
                    return Ok(0);
                }
            };

            let actor = sender.as_player().map(|p| p.gameprofile.id);
            let tag = self.op.tag();
            let mut ok = 0;
            for target in targets {
                let uuid = target.gameprofile.id;
                let meta = TxMeta::new(tag, actor, format!("{tag} 命令"));
                let result = match self.op {
                    AdminOp::Give => self.service.deposit(uuid, currency, amount, meta).await,
                    AdminOp::Take => self.service.withdraw(uuid, currency, amount, meta).await,
                    AdminOp::Set => self.service.set(uuid, currency, amount, meta).await,
                };
                match result {
                    Ok(new_balance) => {
                        ok += 1;
                        let verb = match self.op {
                            AdminOp::Give => "获得了",
                            AdminOp::Take => "被扣除",
                            AdminOp::Set => "被设为",
                        };
                        target
                            .send_system_message(&info_text(format!(
                                "你的 {} {verb} {}，当前余额 {}",
                                cdef.display_name,
                                format_cn(amount),
                                format_cn(new_balance),
                            )))
                            .await;
                    }
                    Err(e) => {
                        sender
                            .send_message(err_text(format!(
                                "对 {} 操作失败：{e}",
                                target.gameprofile.name
                            )))
                            .await;
                    }
                }
            }
            sender
                .send_message(ok_text(format!(
                    "完成：{tag} {} {}，影响 {ok} 名玩家",
                    format_cn(amount),
                    cdef.display_name
                )))
                .await;
            Ok(ok)
        })
    }
}

/// `/eco balance` — 查询自己全部货币。
struct BalanceSelfExecutor {
    service: Arc<dyn EconomyService>,
    config: Arc<Config>,
}

impl CommandExecutor for BalanceSelfExecutor {
    fn execute<'a>(
        &'a self,
        sender: &'a CommandSender,
        _server: &'a Server,
        _args: &'a ConsumedArgs<'a>,
    ) -> CommandResult<'a> {
        Box::pin(async move {
            let Some(player) = sender.as_player() else {
                sender
                    .send_message(err_text("只有玩家能查询自己的余额"))
                    .await;
                return Ok(0);
            };
            match self.service.balances(player.gameprofile.id).await {
                Ok(rows) => {
                    sender
                        .send_message(render_balances(&self.config, "你的余额", &rows))
                        .await;
                    Ok(1)
                }
                Err(e) => {
                    sender
                        .send_message(err_text(format!("查询失败：{e}")))
                        .await;
                    Ok(0)
                }
            }
        })
    }
}

/// `/eco balance <player>` — 查询他人余额（需 admin）。
struct BalanceOtherExecutor {
    service: Arc<dyn EconomyService>,
    config: Arc<Config>,
}

impl CommandExecutor for BalanceOtherExecutor {
    fn execute<'a>(
        &'a self,
        sender: &'a CommandSender,
        server: &'a Server,
        args: &'a ConsumedArgs<'a>,
    ) -> CommandResult<'a> {
        Box::pin(async move {
            if !sender.has_permission(server, PERM_ADMIN).await {
                sender.send_message(err_text("你没有权限查询他人余额")).await;
                return Ok(0);
            }
            let targets = PlayersArgumentConsumer::find_arg(args, ARG_PLAYERS)?;
            let Some(target) = targets.first() else {
                sender.send_message(err_text("未找到目标玩家")).await;
                return Ok(0);
            };
            match self.service.balances(target.gameprofile.id).await {
                Ok(rows) => {
                    let title = format!("{} 的余额", target.gameprofile.name);
                    sender
                        .send_message(render_balances(&self.config, &title, &rows))
                        .await;
                    Ok(1)
                }
                Err(e) => {
                    sender
                        .send_message(err_text(format!("查询失败：{e}")))
                        .await;
                    Ok(0)
                }
            }
        })
    }
}

/// `/eco pay <player> <currency> <amount>` — 玩家间转账。
struct PayExecutor {
    service: Arc<dyn EconomyService>,
    config: Arc<Config>,
}

impl CommandExecutor for PayExecutor {
    fn execute<'a>(
        &'a self,
        sender: &'a CommandSender,
        _server: &'a Server,
        args: &'a ConsumedArgs<'a>,
    ) -> CommandResult<'a> {
        Box::pin(async move {
            let Some(player) = sender.as_player() else {
                sender.send_message(err_text("只有玩家能转账")).await;
                return Ok(0);
            };
            let targets = PlayersArgumentConsumer::find_arg(args, ARG_PLAYERS)?;
            let currency = CurrencyArg::find_arg(args, ARG_CURRENCY)?;
            let amount_raw = SimpleArgConsumer::find_arg(args, ARG_AMOUNT)?;

            let Some(cdef) = self.config.find_currency(currency) else {
                sender
                    .send_message(err_text(format!("未知货币：{currency}")))
                    .await;
                return Ok(0);
            };
            let amount = match parse_cn(amount_raw) {
                Ok(a) => a,
                Err(e) => {
                    sender
                        .send_message(err_text(format!("金额无效：{e}")))
                        .await;
                    return Ok(0);
                }
            };
            let Some(target) = targets.first() else {
                sender.send_message(err_text("未找到目标玩家")).await;
                return Ok(0);
            };
            if target.gameprofile.id == player.gameprofile.id {
                sender.send_message(err_text("不能转账给自己")).await;
                return Ok(0);
            }

            let meta = TxMeta::new("pay", Some(player.gameprofile.id), "pay 命令");
            match self
                .service
                .transfer(
                    player.gameprofile.id,
                    target.gameprofile.id,
                    currency,
                    amount,
                    meta,
                )
                .await
            {
                Ok((from_bal, to_bal)) => {
                    player
                        .send_system_message(&ok_text(format!(
                            "你向 {} 转账 {} {}，余额 {}",
                            target.gameprofile.name,
                            format_cn(amount),
                            cdef.display_name,
                            format_cn(from_bal),
                        )))
                        .await;
                    target
                        .send_system_message(&info_text(format!(
                            "你收到 {} 的转账 {} {}，余额 {}",
                            player.gameprofile.name,
                            format_cn(amount),
                            cdef.display_name,
                            format_cn(to_bal),
                        )))
                        .await;
                    Ok(1)
                }
                Err(e) => {
                    sender
                        .send_message(err_text(format!("转账失败：{e}")))
                        .await;
                    Ok(0)
                }
            }
        })
    }
}

/// `/eco random <player> <currency> <min> <max>` — 范围随机发放（需 admin）。
struct RandomExecutor {
    service: Arc<dyn EconomyService>,
    config: Arc<Config>,
}

impl CommandExecutor for RandomExecutor {
    fn execute<'a>(
        &'a self,
        sender: &'a CommandSender,
        server: &'a Server,
        args: &'a ConsumedArgs<'a>,
    ) -> CommandResult<'a> {
        Box::pin(async move {
            if !sender.has_permission(server, PERM_ADMIN).await {
                sender.send_message(err_text("你没有权限执行该操作")).await;
                return Ok(0);
            }
            let targets = PlayersArgumentConsumer::find_arg(args, ARG_PLAYERS)?;
            let currency = CurrencyArg::find_arg(args, ARG_CURRENCY)?;
            let min_raw = SimpleArgConsumer::find_arg(args, ARG_MIN)?;
            let max_raw = SimpleArgConsumer::find_arg(args, ARG_MAX)?;

            let Some(cdef) = self.config.find_currency(currency) else {
                sender
                    .send_message(err_text(format!("未知货币：{currency}")))
                    .await;
                return Ok(0);
            };
            let (min, max) = match (parse_cn(min_raw), parse_cn(max_raw)) {
                (Ok(lo), Ok(hi)) => (lo, hi),
                _ => {
                    sender.send_message(err_text("最小/最大金额无效")).await;
                    return Ok(0);
                }
            };
            if min <= 0 {
                sender.send_message(err_text("随机下限必须为正")).await;
                return Ok(0);
            }
            if min > max {
                sender.send_message(err_text("下限不能大于上限")).await;
                return Ok(0);
            }

            let actor = sender.as_player().map(|p| p.gameprofile.id);
            let mut ok = 0;
            for target in targets {
                // rng 用完即弃，绝不跨 await 持有。
                let amount = {
                    let mut rng = rand::rng();
                    rng.random_range(min..=max)
                };
                let meta = TxMeta::new("random", actor, "random 命令");
                match self
                    .service
                    .deposit(target.gameprofile.id, currency, amount, meta)
                    .await
                {
                    Ok(new_balance) => {
                        ok += 1;
                        target
                            .send_system_message(&info_text(format!(
                                "你随机获得 {} {}，当前余额 {}",
                                format_cn(amount),
                                cdef.display_name,
                                format_cn(new_balance),
                            )))
                            .await;
                    }
                    Err(e) => {
                        sender
                            .send_message(err_text(format!(
                                "对 {} 发放失败：{e}",
                                target.gameprofile.name
                            )))
                            .await;
                    }
                }
            }
            sender
                .send_message(ok_text(format!("随机发放完成，影响 {ok} 名玩家")))
                .await;
            Ok(ok)
        })
    }
}

/// 一个 admin 子命令分支：`<name> <player> <currency> <amount>`。
fn admin_branch(
    name: &'static str,
    op: AdminOp,
    service: &Arc<dyn EconomyService>,
    config: &Arc<Config>,
    keys: &Arc<Vec<String>>,
) -> NonLeafNodeBuilder {
    literal(name).then(
        argument(ARG_PLAYERS, PlayersArgumentConsumer).then(
            argument(ARG_CURRENCY, CurrencyArg::new(keys.clone())).then(
                argument(ARG_AMOUNT, SimpleArgConsumer).execute(AdminExecutor {
                    service: service.clone(),
                    config: config.clone(),
                    op,
                }),
            ),
        ),
    )
}

/// 构建 `/eco`（别名 `/money`、`/economy`）完整命令树。
#[must_use]
pub fn build_command_tree(service: &Arc<dyn EconomyService>, config: &Arc<Config>) -> CommandTree {
    let keys = Arc::new(config.currency_keys());
    CommandTree::new(["eco", "money", "economy"], DESCRIPTION)
        .then(
            literal("balance")
                .execute(BalanceSelfExecutor {
                    service: service.clone(),
                    config: config.clone(),
                })
                .then(
                    argument(ARG_PLAYERS, PlayersArgumentConsumer).execute(BalanceOtherExecutor {
                        service: service.clone(),
                        config: config.clone(),
                    }),
                ),
        )
        .then(admin_branch("give", AdminOp::Give, service, config, &keys))
        .then(admin_branch("take", AdminOp::Take, service, config, &keys))
        .then(admin_branch("set", AdminOp::Set, service, config, &keys))
        .then(
            literal("pay").then(
                argument(ARG_PLAYERS, PlayersArgumentConsumer).then(
                    argument(ARG_CURRENCY, CurrencyArg::new(keys.clone())).then(
                        argument(ARG_AMOUNT, SimpleArgConsumer).execute(PayExecutor {
                            service: service.clone(),
                            config: config.clone(),
                        }),
                    ),
                ),
            ),
        )
        .then(
            literal("random").then(
                argument(ARG_PLAYERS, PlayersArgumentConsumer).then(
                    argument(ARG_CURRENCY, CurrencyArg::new(keys.clone())).then(
                        argument(ARG_MIN, SimpleArgConsumer).then(
                            argument(ARG_MAX, SimpleArgConsumer).execute(RandomExecutor {
                                service: service.clone(),
                                config: config.clone(),
                            }),
                        ),
                    ),
                ),
            ),
        )
}
