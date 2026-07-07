//! EasyEconomy —— Ember(Pumpkin) 原生插件：MySQL 支撑的多货币经济系统。
//!
//! - 命令 `/eco`（别名 `/money`、`/economy`）：balance / give / take / set / pay / random。
//! - 金额 `i64` 无小数，展示压成「万/亿/万亿」；扣款走 DB 原子条件更新，防并发双花。
//! - 通过 `register_service("easyeconomy")` 暴露 [`easyeconomy_api::EconomyHandle`] 给第三方插件。
//!
//! 部署前提：多服共享同一 MySQL + 离线模式（经济一律按 UUID 存）。

// `#[plugin_impl]` 宏把 on_load 展开成 `GLOBAL_RUNTIME.block_on(async { Box::pin(async { .. }) })`，
// 外层 async 产出未 await 的 future，触发 clippy::async_yields_async；宏无法改，crate 级 allow。
#![allow(clippy::async_yields_async)]

use std::sync::Arc;

use easyeconomy_api::{EconomyHandle, EconomyService};
use pumpkin::plugin::api::events::player::player_join::PlayerJoinEvent;
use pumpkin::plugin::{Context, EventPriority};
use pumpkin_api_macros::{plugin_impl, plugin_method};
use pumpkin_util::PermissionLvl;
use pumpkin_util::permission::{Permission, PermissionDefault};

mod args;
mod commands;
mod config;
mod db;
mod events;
mod service;

use crate::config::Config;
use crate::db::Db;
use crate::events::JoinHandler;
use crate::service::EconomyServiceImpl;

/// `register_service` 名与权限命名空间。
const SERVICE_NAME: &str = "easyeconomy";
const PERM_USE: &str = "easyeconomy:command.use";
const PERM_ADMIN: &str = "easyeconomy:command.admin";

#[plugin_method]
async fn on_load(&mut self, context: Arc<Context>) -> Result<(), String> {
    context.init_log();

    // 1) 读配置（首启写默认 config.toml）。
    let data_folder = context.get_data_folder();
    let config = Arc::new(
        Config::load_or_create(&data_folder).map_err(|e| format!("加载配置失败: {e}"))?,
    );

    // 2) 建池 + 建表（坏 DSN / 不可达数据库在此响亮失败）。
    let db = Arc::new(
        Db::connect(
            &config.database.url,
            config.economy.money_cap,
            config.database.max_connections,
            config.database.acquire_timeout_secs,
        )
        .await?,
    );

    // 3) 服务实现。
    let svc: Arc<dyn EconomyService> =
        Arc::new(EconomyServiceImpl::new(db.clone(), config.economy.money_cap));

    // 4) 权限：查询/转账人人可用；发钱/扣钱/设置/随机需 OP4。
    let perms = [
        Permission::new(
            PERM_USE,
            "使用 EasyEconomy 基础命令（查询/转账）",
            PermissionDefault::Allow,
        ),
        Permission::new(
            PERM_ADMIN,
            "EasyEconomy 管理操作（发钱/扣钱/设置/随机）",
            PermissionDefault::Op(PermissionLvl::Four),
        ),
    ];
    for perm in perms {
        if let Err(e) = context.register_permission(perm).await {
            context.log(format!("easyeconomy: 权限注册失败: {e}"));
        }
    }

    // 5) 命令树。
    let tree = commands::build_command_tree(&svc, &config);
    context.register_command(tree, PERM_USE).await;

    // 6) 进服记录玩家（改名史 / giveall 全集）。
    context
        .register_event::<PlayerJoinEvent, JoinHandler>(
            Arc::new(JoinHandler::new(db.clone())),
            EventPriority::Normal,
            false,
        )
        .await;

    // 7) 暴露服务给第三方插件。
    context
        .register_service(SERVICE_NAME, Arc::new(EconomyHandle::new(svc.clone())))
        .await;

    context.log("EasyEconomy 已加载：/eco 命令与 EconomyService 就绪。");
    Ok(())
}

#[plugin_impl]
pub struct EasyEconomy;

impl EasyEconomy {
    /// 由生成的 `plugin()` 工厂调用。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Default for EasyEconomy {
    fn default() -> Self {
        Self::new()
    }
}
