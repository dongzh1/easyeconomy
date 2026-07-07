//! 命令参数消费器。
//!
//! [`CurrencyArg`]：透传货币 key 字符串 + tab 补全出配置里的货币；
//! 货币是否存在的校验放在 executor（此处只负责解析与补全）。
//! 金额参数直接复用现成的 `SimpleArgConsumer`，在 executor 里用 `parse_cn` 解析「5万/3亿」。

use std::sync::Arc;

use pumpkin::command::args::{
    Arg, ArgumentConsumer, ConsumeResult, ConsumedArgs, FindArg, GetClientSideArgParser,
    SuggestResult,
};
use pumpkin::command::dispatcher::CommandError;
use pumpkin::command::tree::RawArgs;
use pumpkin::command::CommandSender;
use pumpkin::server::Server;
use pumpkin_protocol::java::client::play::{ArgumentType, CommandSuggestion, SuggestionProviders};

/// 货币名参数：解析为字符串，补全出配置货币 key。
pub struct CurrencyArg {
    keys: Arc<Vec<String>>,
}

impl CurrencyArg {
    /// 用当前配置的货币 key 列表构造。
    #[must_use]
    pub fn new(keys: Arc<Vec<String>>) -> Self {
        Self { keys }
    }
}

impl GetClientSideArgParser for CurrencyArg {
    fn get_client_side_parser(&self) -> ArgumentType {
        ArgumentType::ResourceLocation
    }

    fn get_client_side_suggestion_type_override(&self) -> Option<SuggestionProviders> {
        // 只有返回 AskServer，服务端的 suggest() 才会被调用。
        Some(SuggestionProviders::AskServer)
    }
}

impl ArgumentConsumer for CurrencyArg {
    fn consume<'a, 'b>(
        &'a self,
        _sender: &'a CommandSender,
        _server: &'a Server,
        args: &'b mut RawArgs<'a>,
    ) -> ConsumeResult<'a> {
        let value = args.pop().map(|arg| arg.value);
        Box::pin(async move { value.map(Arg::Simple) })
    }

    fn suggest<'a>(
        &'a self,
        _sender: &CommandSender,
        _server: &'a Server,
        _input: &'a str,
    ) -> SuggestResult<'a> {
        let suggestions: Vec<CommandSuggestion> = self
            .keys
            .iter()
            .map(|k| CommandSuggestion::new(k.clone(), None))
            .collect();
        Box::pin(async move { Ok(Some(suggestions)) })
    }
}

impl<'a> FindArg<'a> for CurrencyArg {
    type Data = &'a str;

    fn find_arg(args: &'a ConsumedArgs, name: &str) -> Result<Self::Data, CommandError> {
        match args.get(name) {
            Some(Arg::Simple(s)) => Ok(s),
            _ => Err(CommandError::InvalidConsumption(Some(name.to_string()))),
        }
    }
}
