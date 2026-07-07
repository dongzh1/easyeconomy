//! 插件配置：`plugins/easyeconomy/config.toml`（首启自动写默认值，热读）。

use std::path::Path;

use serde::{Deserialize, Serialize};

/// 顶层配置。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    /// 数据库连接。
    pub database: DatabaseConfig,
    /// 经济规则。
    pub economy: EconomyConfig,
    /// 货币定义（加货币零改表，只需在此增删）。
    pub currencies: Vec<CurrencyDef>,
}

/// MySQL 连接配置。多服共享同一库，故用单一 DSN。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct DatabaseConfig {
    /// 连接 URL，如 `mysql://user:pass@localhost:3306/ember`。
    pub url: String,
    /// 连接池上限（多实例总连接 = 实例数 × 本值，注意别超 MySQL max_connections）。
    pub max_connections: u32,
    /// 获取连接超时（秒），掉线时快速失败而非堆积任务。
    pub acquire_timeout_secs: u64,
}

/// 经济规则。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct EconomyConfig {
    /// 单账户金额上限（远低于 i64 上限，保证 BIGINT 加法不溢出）。
    pub money_cap: i64,
    /// 大额显示的最大小数位（0~2）。
    pub max_decimals: u8,
    /// giveall 分批大小。
    pub giveall_batch_size: usize,
}

/// 单个货币的定义。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CurrencyDef {
    /// 落库用 key（稳定，勿随意改）。
    pub key: String,
    /// 展示名。
    pub display_name: String,
    /// 展示符号。
    pub symbol: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            database: DatabaseConfig::default(),
            economy: EconomyConfig::default(),
            currencies: default_currencies(),
        }
    }
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            url: "mysql://user:password@localhost:3306/ember".to_string(),
            max_connections: 8,
            acquire_timeout_secs: 5,
        }
    }
}

impl Default for EconomyConfig {
    fn default() -> Self {
        Self {
            money_cap: 1_000_000_000_000_000,
            max_decimals: 2,
            giveall_batch_size: 500,
        }
    }
}

fn default_currencies() -> Vec<CurrencyDef> {
    vec![
        CurrencyDef {
            key: "coin".to_string(),
            display_name: "金币".to_string(),
            symbol: "$".to_string(),
        },
        CurrencyDef {
            key: "point".to_string(),
            display_name: "点券".to_string(),
            symbol: "点".to_string(),
        },
    ]
}

impl Config {
    /// 从 `data_folder/config.toml` 读取；不存在则写入默认值并返回默认配置。
    ///
    /// # Errors
    /// 读写失败或 TOML 解析失败时返回错误字符串。
    pub fn load_or_create(data_folder: &Path) -> Result<Self, String> {
        let path = data_folder.join("config.toml");
        if path.exists() {
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            toml::from_str(&text).map_err(|e| e.to_string())
        } else {
            let config = Self::default();
            std::fs::create_dir_all(data_folder).map_err(|e| e.to_string())?;
            let text = toml::to_string_pretty(&config).map_err(|e| e.to_string())?;
            std::fs::write(&path, text).map_err(|e| e.to_string())?;
            Ok(config)
        }
    }

    /// 全部货币 key（供命令 tab 补全）。
    #[must_use]
    pub fn currency_keys(&self) -> Vec<String> {
        self.currencies.iter().map(|c| c.key.clone()).collect()
    }

    /// 按 key 查找货币定义。
    #[must_use]
    pub fn find_currency(&self, key: &str) -> Option<&CurrencyDef> {
        self.currencies.iter().find(|c| c.key == key)
    }
}
