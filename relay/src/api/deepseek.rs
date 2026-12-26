use core::{io, num::NonZeroU32, time::Duration};
use std::{fs::File, io::BufReader, time::SystemTime};

use axum::Extension;
use compact_str::CompactString;
use hashbrown::HashMap;
use rmcp::schemars;
use serde::{Deserialize, Serialize};

use super::write;
use crate::libs::{
    dir,
    request::JsonReqult,
    response::JkmxJsonResponse,
    serde::{JsTime, JsTimeD},
};

#[derive_const(Deserialize, schemars::JsonSchema)]
#[schemars(extend("type" = "object"))]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum DeepseekUpdateRequest {
    /// Web 挂载或地址变化时只需传页面信息，省略的模型路由字段沿用旧值。
    Host { data: Host },
    /// 只更新本进程的焦点，卸载时传 null。
    Focus { pid: NonZeroU32, data: Option<Focus> },
    /// 收到本进程第一条路由前，可传官方服务商列表，按上次的服务商决定是否显示余额。
    Quota { pid: NonZeroU32, data: Quota, official: Option<Vec<CompactString>> },
}

#[derive(Clone)]
#[derive_const(Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
struct Web {
    #[serde(skip_serializing_if = "Option::is_none")]
    surface: Option<CompactString>,
    #[serde(skip_serializing_if = "Option::is_none")]
    profile: Option<CompactString>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<CompactString>,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_url: Option<CompactString>,
    #[serde(skip_serializing_if = "Option::is_none")]
    host: Option<CompactString>,
    #[serde(skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<CompactString>,
    #[serde(skip_serializing_if = "Option::is_none")]
    started_at: Option<u64>,
}

impl Web {
    const EMPTY: Self = Self {
        profile: Some(CompactString::const_new("")),
        url: Some(CompactString::const_new("")),
        client_url: Some(CompactString::const_new("")),
        host: Some(CompactString::const_new("")),
        port: Some(0),
        title: Some(CompactString::const_new("")),
        started_at: Some(0),
        surface: None,
    };
}

#[derive(Default)]
#[derive_const(Deserialize, Serialize, schemars::JsonSchema)]
struct Route {
    character: Option<CompactString>,
    provider: Option<CompactString>,
    model: Option<CompactString>,
}

#[derive_const(Deserialize, Serialize, schemars::JsonSchema)]
pub struct Host {
    #[serde(flatten)]
    route: Route,
    #[serde(flatten)]
    web: Web,
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<NonZeroU32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ts: Option<f64>,
}

impl Host {
    fn merge(&mut self, old: Route) {
        const DEEPSEEK: CompactString = CompactString::const_new("deepseek");

        // 只继承路由。切回桌面版时不能把上次的 Web 地址也留下。
        let route = &mut self.route;
        route.character.get_or_insert_with(|| old.character.unwrap_or(DEEPSEEK));
        route.provider.get_or_insert_with(|| old.provider.unwrap_or_default());
        route.model.get_or_insert_with(|| old.model.unwrap_or_default());
    }
}

#[derive(Clone)]
#[derive_const(Deserialize, Serialize, schemars::JsonSchema)]
pub struct Focus {
    focused: bool,
    #[serde(flatten)]
    web: Web,
}

#[derive(Clone)]
#[derive_const(Deserialize, Serialize)]
struct FocusEntry {
    #[serde(default)]
    pid: u32,
    #[serde(deserialize_with = "JsTimeD", serialize_with = "JsTime")]
    ts: SystemTime,
    #[serde(flatten)]
    data: Focus,
}

impl FocusEntry {
    // 最后一个实例退出后，仍保留宿主读取的顶层字段。
    const fn empty(ts: SystemTime) -> Self {
        Self { pid: 0, ts, data: Focus { focused: false, web: Web::EMPTY } }
    }
}

#[derive_const(Serialize)]
struct FocusSnapshot {
    #[serde(flatten)]
    selected: FocusEntry,
    instances: HashMap<NonZeroU32, FocusEntry>,
}

fn focus(mut instances: HashMap<NonZeroU32, FocusEntry>, pid: NonZeroU32, data: Option<Focus>, now: SystemTime) -> FocusSnapshot {
    const STALE: Duration = Duration::from_secs(45);
    const KEEP: Duration = Duration::from_days(1);
    for (&id, entry) in &mut instances {
        if id == pid {
            continue;
        }
        let age = now.duration_since(entry.ts).unwrap_or_default();
        if age <= KEEP {
            entry.pid = id.get();
            entry.data.focused &= age <= STALE;
        }
    }
    if let Some(data) = data {
        instances.insert(pid, FocusEntry { pid: pid.get(), ts: now, data });
    }

    // 优先选中仍在前台的实例，同样状态取最近更新的那个。
    let selected = instances.values()
        .max_by_key(|e| (e.data.focused, e.ts))
        .cloned()
        .unwrap_or_else(|| FocusEntry::empty(now));
    FocusSnapshot { selected, instances }
}

#[derive_const(Default, Deserialize, Serialize, schemars::JsonSchema)]
pub struct Quota {
    #[serde(skip_serializing_if = "Option::is_none")]
    lines: Option<Vec<CompactString>>,
    /// 旧插件把余额写在单个 text 字段里。
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<CompactString>,
    #[serde(skip_serializing_if = "Option::is_none")]
    balance: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "std::collections::HashMap<CompactString, f64>")]
    balances: Option<HashMap<CompactString, f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    low: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hidden: Option<CompactString>,
    #[serde(skip_serializing_if = "Option::is_none")]
    missing: Option<CompactString>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<CompactString>,
}

impl Quota {
    fn has_balance(&self) -> bool {
        self.hidden.is_none() && self.missing.is_none()
            && (self.lines.as_ref().is_some_and(|v| !v.is_empty())
                || self.text.as_ref().is_some_and(|s| !s.is_empty()))
    }

    fn hidden(provider: CompactString) -> Self {
        const PROVIDER: CompactString = CompactString::const_new("provider");

        Self {
            lines: Some(Vec::new()),
            low: Some(false),
            hidden: Some(PROVIDER),
            provider: Some(provider),
            ..Self::default()
        }
    }
}

#[derive_const(Deserialize, Serialize)]
struct QuotaFile {
    pid: NonZeroU32,
    #[serde(flatten)]
    data: Quota,
}

fn quota(file: &File, pid: NonZeroU32, data: Quota, now: SystemTime) -> io::Result<Option<QuotaFile>> {
    if !data.has_balance()
        && let Some(old) = serde_json::from_reader::<_, Option<QuotaFile>>(BufReader::new(file))?
        && old.pid != pid && old.data.has_balance()
        && now.duration_since(file.metadata()?.modified()?).unwrap_or_default().as_secs() < 600
    {
        return Ok(None);
    }
    Ok(Some(QuotaFile { pid, data }))
}

fn last_provider() -> io::Result<Option<CompactString>> {
    let path = dir::base_with::<"-host.json">("deepseek");
    let f = match File::options().read(true).open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    f.lock_shared()?;
    Ok(serde_json::from_reader::<_, Route>(BufReader::new(&f))?.provider.filter(|p| !p.is_empty()))
}

pub fn main(req: DeepseekUpdateRequest, now: SystemTime) -> JkmxJsonResponse {
    match req {
        DeepseekUpdateRequest::Host { mut data } => write::locked("deepseek-host.json", true, |f| {
            data.merge(serde_json::from_reader(BufReader::new(f))?);
            Ok(Some(data))
        }),
        DeepseekUpdateRequest::Focus { pid, data } => write::locked("deepseek-web-focus.json", true, |f| {
            Ok(Some(focus(serde_json::from_reader(BufReader::new(f))?, pid, data, now)))
        }),
        DeepseekUpdateRequest::Quota { pid, mut data, official } => {
            if let Some(official) = official
                && let Some(provider) = last_provider()?
                && !official.contains(&provider)
            {
                data = Quota::hidden(provider);
            }
            write::locked("deepseek-quota.json", true, |f| quota(f, pid, data, now))
        }
    }
}

pub async fn http(Extension(now): Extension<SystemTime>, req: JsonReqult<DeepseekUpdateRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || main(req?.0, now)).await?
}
