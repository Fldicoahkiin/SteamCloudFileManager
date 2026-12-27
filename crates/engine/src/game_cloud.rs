//! 单个游戏的云同步：开关（和 Steam 的“属性 → 常规”里是同一个）和重新同步。经调试端口操作 Steam 客户端。

use crate::cdp_client::CdpClient;
use crate::language::say;
use anyhow::{Result, bail};
use serde::Deserialize;

/// Steam 客户端里一个游戏的云同步开关。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct GameCloud {
    /// 开发者给游戏开通了云存档。
    pub available: bool,
    pub enabled: bool,
}

// 登记以后 Steam 马上给出一次当前的内容；不认识的应用不会有回应
const READ: &str = r"
    const read = () => new Promise(done => {
        let handle;
        const finish = details => {
            clearTimeout(timer);
            setTimeout(() => handle?.unregister?.());
            done(details && { available: details.bCloudAvailable === true, enabled: details.bCloudEnabledForApp === true });
        };
        const timer = setTimeout(finish, 4000, null);
        handle = SteamClient.Apps.RegisterForAppDetails(APP, finish);
    });";

/// 读出开关；Steam 不认识这个应用时为 `None`。
pub fn read(app_id: u32) -> Result<Option<GameCloud>> {
    let value =
        CdpClient::connect_to_client_ui()?.evaluate(&script(app_id, "return await read();"))?;
    Ok(serde_json::from_value(value)?)
}

/// 打开或关上，等到 Steam 里真的变了才算成功。云端已有的文件不受影响。
pub fn set(app_id: u32, enabled: bool) -> Result<()> {
    // Steam 只提供“切换”，所以先看现在是什么
    let change = format!(
        r"
        const wanted = {enabled};
        let now = await read();
        if (!now || now.enabled === wanted) return now;
        SteamClient.Apps.ToggleAppSteamCloudEnabled(APP);
        for (let attempt = 0; attempt < 20 && now?.enabled !== wanted; attempt++) {{
            await new Promise(done => setTimeout(done, 250));
            now = await read();
        }}
        return now;"
    );
    let value = CdpClient::connect_to_client_ui()?.evaluate(&script(app_id, &change))?;
    match serde_json::from_value::<Option<GameCloud>>(value)? {
        Some(now) if now.enabled == enabled => Ok(()),
        Some(_) => bail!(say!(
            "Steam 没有改动这个开关",
            "Steam did not change the switch"
        )),
        None => bail!(say!(
            "Steam 里没有这个应用的信息",
            "Steam knows nothing about this app"
        )),
    }
}

/// 让 Steam 现在再同步一次这个游戏，和它自己的“重试同步”一样。结果在同步日志里。
pub fn sync_again(app_id: u32) -> Result<()> {
    let script = format!("SteamClient.Cloud.RetryAppSync({app_id}); true");
    CdpClient::connect_to_client_ui()?.evaluate(&script)?;
    Ok(())
}

fn script(app_id: u32, body: &str) -> String {
    format!("(async () => {{ const APP = {app_id}; {READ} {body} }})()")
}
