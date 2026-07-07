//! 事件处理：玩家进服时记录到 `easyeconomy_known_players`（改名史 / giveall 全集）。

use std::sync::Arc;

use pumpkin::plugin::api::events::player::player_join::PlayerJoinEvent;
use pumpkin::plugin::{BoxFuture, EventHandler};
use pumpkin::server::Server;

use crate::db::Db;

/// 进服记录处理器，只读事件（`blocking = false`）。
pub struct JoinHandler {
    db: Arc<Db>,
}

impl JoinHandler {
    /// 绑定数据层。
    #[must_use]
    pub fn new(db: Arc<Db>) -> Self {
        Self { db }
    }
}

impl EventHandler<PlayerJoinEvent> for JoinHandler {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a PlayerJoinEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let uuid = event.player.gameprofile.id.to_string();
            let name = event.player.gameprofile.name.clone();
            if let Err(e) = self.db.upsert_known_player(&uuid, &name).await {
                tracing::warn!("easyeconomy: 记录玩家 {name} 失败: {e}");
            }
        })
    }
}
