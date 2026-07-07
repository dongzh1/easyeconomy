# EasyEconomy

Ember（[Pumpkin](https://github.com/Pumpkin-MC/Pumpkin) fork）的**原生多货币经济插件**，用 Rust 编写，MySQL 落库。

> ⚠️ 这是一个 **native 插件**（`cdylib`），必须与它要加载进的服务端**同源编译**。
> 本仓库通过 `path` 依赖隔壁的 Ember 服务端源码，**要求 Ember 仓库位于 `../Ember`**。
> 本项目**不修改 Ember 的任何文件**。

## 功能

- **多货币**：在 `config.toml` 里增删货币，零改表。
- **命令 `/eco`**（别名 `/money`、`/economy`）：
  | 命令 | 说明 | 权限 |
  |---|---|---|
  | `/eco balance` | 查自己全部货币 | `command.use`（默认所有人） |
  | `/eco balance <玩家>` | 查他人 | `command.admin`（OP4） |
  | `/eco give <玩家> <货币> <金额>` | 发放 | `command.admin` |
  | `/eco take <玩家> <货币> <金额>` | 扣除 | `command.admin` |
  | `/eco set <玩家> <货币> <金额>` | 设为绝对值 | `command.admin` |
  | `/eco pay <玩家> <货币> <金额>` | 玩家间转账 | `command.use` |
  | `/eco random <玩家> <货币> <min> <max>` | 范围随机发放 | `command.admin` |
- **金额**：`i64` 无小数；`<玩家>` 支持 `@a`/`@r` 等选择器；`<金额>` 支持中文单位输入（`5万`、`3.5亿`）。
- **展示**：大额压成「万 / 亿 / 万亿」。
- **并发安全**：扣款走 DB 原子条件更新（`UPDATE ... WHERE balance >= ?`），转账用事务，适配多服共享同一 MySQL。
- **审计**：每次变更写 `easyeconomy_ledger` 流水（含操作者、幂等键）。
- **跨插件**：`register_service("easyeconomy")` 暴露 `EconomyHandle`，其他插件依赖 `easyeconomy-api` 即可调用。

## 目录结构

```
easyeconomy/
├─ Cargo.toml            # workspace（path 依赖 ../Ember）
├─ easyeconomy-api/      # 稳定跨插件接口（EconomyService / EconomyHandle / 金额格式化）
└─ easyeconomy/          # 主插件（cdylib）：config / db / service / args / events / commands
```

数据表：`easyeconomy_balance`（余额，按 UUID 存）、`easyeconomy_ledger`（流水 + 幂等）、`easyeconomy_known_players`（玩家全集 / 改名史）。

## 构建

前提：`../Ember` 存在（即 `D:\ideaProject\Ember`），且能编译。

```sh
cargo build -p easyeconomy --release
```

产物：`target/release/easyeconomy.dll`（Windows）/ `libeasyeconomy.so`（Linux）。

## 部署

1. 把产物复制为服务端运行目录下的 `plugins/easyeconomy.dll`。
2. 首次启动会在 `plugins/easyeconomy/config.toml` 写入默认配置，编辑其中的 MySQL DSN 与货币定义后重启。

```toml
[database]
url = "mysql://user:password@localhost:3306/ember"
max_connections = 8
acquire_timeout_secs = 5

[economy]
money_cap = 1000000000000000   # 单账户上限，远低于 i64 上限
max_decimals = 2

[[currencies]]
key = "coin"
display_name = "金币"
symbol = "$"
```

> Windows 下 native 插件不能热卸载，改动插件需重启服务端。

## 状态

MVP：balance / give / take / set / pay / random 已实现。
规划中：giveall（含离线玩家、二次确认）、migrate（离线改名迁移）、展示缓存。

## 部署前提

- **多服共享一个 MySQL**：任意实例都可写，真相在 DB。
- **离线模式**：Ember 离线 UUID 为私有算法，经济一律按 UUID 存；改名会换 UUID，需后续 `migrate` 迁移，**不要与外部原版工具对账**。
