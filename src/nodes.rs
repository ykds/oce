use crate::config::{Engine::*, Profile};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Serialize, Deserialize)]
pub struct Node {
    pub host: String,
    pub port: u16,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Cluster {
    pub extra: Vec<Node>,
    pub replica_set: String,
    pub read: ReadMode,
    #[serde(skip)]
    cursor: Arc<AtomicUsize>,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReadMode {
    #[default]
    Primary,
    PrimaryPreferred,
    SecondaryPreferred,
    Secondary,
    Nearest,
}
impl Cluster {
    pub fn empty(&self) -> bool {
        self.extra.is_empty() && self.replica_set.is_empty() && self.read == ReadMode::Primary
    }
}

impl Profile {
    pub fn endpoints(&self) -> impl Iterator<Item = (&str, u16)> {
        std::iter::once((self.host.as_str(), self.port))
            .chain(self.cluster.extra.iter().map(|n| (n.host.as_str(), n.port)))
    }
    pub fn addresses(&self) -> String {
        self.endpoints()
            .map(|(h, p)| format!("{h}:{p}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
    pub fn check_nodes(&self) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        for (i, (h, p)) in self.endpoints().enumerate() {
            ensure!(p > 0, "节点 {} 的端口范围为 1 到 65535", i + 1);
            ensure!(
                !h.is_empty()
                    && h.chars()
                        .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c)),
                "节点 {} 需要主机名或 IPv4 地址",
                i + 1
            );
            ensure!(
                seen.insert((h.to_ascii_lowercase(), p)),
                "节点 {} 的地址和端口重复",
                i + 1
            );
        }
        Ok(())
    }
    pub fn http_nodes(&self) -> Vec<(&str, u16)> {
        let mut nodes: Vec<_> = self.endpoints().collect();
        let count = nodes.len();
        if self.engine == ClickHouse && count > 1 {
            nodes.rotate_left(self.cluster.cursor.fetch_add(1, Ordering::Relaxed) % count);
        }
        nodes
    }

    // Import only address data. Never put URI credentials in the visible host editor.
    pub fn import_nodes(&mut self, text: &str) -> Result<()> {
        let mut next = self.clone();
        let mut list = text.trim();
        ensure!(
            !list.contains('@'),
            "请移除 URI 中的账号和密码，在身份验证区单独填写"
        );
        if let Some((scheme, rest)) = list.split_once("://") {
            ensure!(
                self.engine == MongoDB && scheme == "mongodb",
                "仅支持 MongoDB URI，其他类型请粘贴主机和端口列表"
            );
            let (base, options) = rest.split_once('?').unwrap_or((rest, ""));
            let (hosts, db) = base.split_once('/').unwrap_or((base, ""));
            ensure!(!db.contains(['/', '%', '#']), "请单独填写数据库名");
            list = hosts;
            next.db = db.into();
            next.cluster.replica_set.clear();
            next.cluster.read = ReadMode::Primary;
            let params = reqwest::Url::parse(&format!("http://localhost/?{options}"))?;
            for (key, value) in params.query_pairs() {
                match key.as_ref() {
                    "replicaSet" => next.cluster.replica_set = value.into_owned(),
                    "authSource" => next.auth = value.into_owned(),
                    "tls" | "ssl" => next.tls = value.parse()?,
                    "readPreference" => {
                        next.cluster.read =
                            serde_json::from_value(serde_json::Value::String(value.into_owned()))
                                .map_err(|_| anyhow::anyhow!("无效的读取偏好"))?
                    }
                    _ => bail!("URI 含未支持的选项，请手动填写节点"),
                }
            }
        }
        let mut nodes = Vec::new();
        for raw in list.replace("\r\n", "\n").split([',', '\n']) {
            let (host, port) = match raw.trim().split_once(':') {
                Some((h, p)) => (h, p.parse().unwrap_or(0)),
                None => (
                    raw.trim(),
                    if text.trim().starts_with("mongodb://") {
                        27017
                    } else {
                        self.port
                    },
                ),
            };
            nodes.push(Node {
                host: host.trim().into(),
                port,
            });
        }
        let mut nodes = nodes.into_iter();
        let first = nodes.next().unwrap();
        next.host = first.host;
        next.port = first.port;
        next.cluster.extra = nodes.collect();
        next.check_nodes()?;
        *self = next;
        Ok(())
    }
}

#[test]
fn import_is_atomic_and_compatible() {
    let mut p = MongoDB.new_profile();
    let old = serde_json::to_value(&p).unwrap();
    assert!(old.get("cluster").is_none());
    p = serde_json::from_value(old).unwrap();
    p.import_nodes(
        "mongodb://a:27018,b,c/db?replicaSet=rs0&readPreference=primaryPreferred&tls=true",
    )
    .unwrap();
    assert_eq!(p.addresses(), "a:27018, b:27017, c:27017");
    assert!(
        p.tls
            && p.cluster.read == ReadMode::PrimaryPreferred
            && p.cluster.replica_set == "rs0"
            && p.db == "db"
    );
    for bad in [
        "a,A",
        "a,b:65536",
        "a,,b",
        "mongodb://user:secret@host",
        "mongodb://a,b/?unknown=1",
    ] {
        assert!(p.import_nodes(bad).is_err());
        assert_eq!(p.host, "a");
    }
}

use eframe::egui::*;
#[derive(Default)]
pub struct NodeForm {
    ports: Vec<String>,
    focused_host: Option<(Id, usize)>,
}
impl NodeForm {
    pub fn new(p: &Profile) -> Self {
        Self {
            ports: p.endpoints().map(|(_, port)| port.to_string()).collect(),
            focused_host: None,
        }
    }
    pub fn show(&mut self, ui: &mut Ui, p: &mut Profile, notice: &mut String) {
        if let Some((id, index)) = self.focused_host.take()
            && ui.memory(|m| m.has_focus(id))
            && let Some(text) = ui.input_mut(|i| {
                let pos = i
                    .events
                    .iter()
                    .position(|v| matches!(v, Event::Paste(s) if s.contains([',',':','@','\n'])))?;
                if let Event::Paste(s) = i.events.remove(pos) {
                    Some(s)
                } else {
                    None
                }
            })
        {
            if !text.trim().contains([',', '\n', '@', '/'])
                && let Some((host, port)) = text.trim().split_once(':')
            {
                if index == 0 {
                    p.host = host.to_owned();
                } else {
                    p.cluster.extra[index - 1].host = host.to_owned();
                }
                self.ports[index] = port.to_owned();
            } else {
                match p.import_nodes(&text) {
                    Ok(()) => {
                        *self = Self::new(p);
                        notice.clear();
                    }
                    Err(e) => *notice = e.to_string(),
                }
            }
        }
        let multi = !p.cluster.extra.is_empty();
        let mut remove = None;
        let mut add = false;
        let mut row = |ui: &mut Ui, i: usize, host: &mut String, port: &mut u16| {
            ui.push_id(("node", i), |ui| {
                ui.horizontal_top(|ui| {
                    let width = if multi { 335. } else { 276. };
                    let r = crate::field(ui, width, "主机", host, false)
                        .on_hover_text("粘贴逗号或换行分隔的地址列表可替换所有节点。MongoDB 支持无凭据的 mongodb:// URI");
                    if ui.memory(|m| m.has_focus(r.id)) {
                        self.focused_host = Some((r.id, i));
                    }
                    crate::field(ui, 96., "端口", &mut self.ports[i], false);
                    *port = self.ports[i].trim().parse().unwrap_or(0);
                    ui.vertical(|ui| {
                        ui.add_space(23.);
                        if multi {
                            if ui.add_sized([40., 36.], Button::new("−"))
                                .on_hover_text("移除此节点").clicked() {
                                remove = Some(i);
                            }
                        } else {
                            add = ui.add_sized([100., 36.], Button::new("＋ 添加节点")).clicked();
                        }
                    });
                });
            });
        };
        row(ui, 0, &mut p.host, &mut p.port);
        if multi {
            for (i, n) in p.cluster.extra.iter_mut().enumerate() {
                row(ui, i + 1, &mut n.host, &mut n.port);
            }
            ui.horizontal(|ui| {
                ui.weak(match p.engine {
                    Postgres => "按顺序查找可写节点",
                    ClickHouse => "轮询节点，连接失败时顺延",
                    TDengine => "按顺序连接 taosAdapter",
                    MongoDB => "自动发现集群节点",
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    add = ui.button("＋ 添加节点").clicked();
                });
            });
        }
        if let Some(i) = remove {
            let n = p.cluster.extra.remove(i.saturating_sub(1));
            if i == 0 {
                p.host = n.host;
                p.port = n.port;
            }
            self.focused_host = None;
            self.ports.remove(i);
            notice.clear();
        }
        if add {
            p.cluster.extra.push(Node {
                host: String::new(),
                port: p.port,
            });
            self.ports.push(self.ports[0].clone());
            ui.scroll_to_cursor(Some(Align::BOTTOM));
        }
        if p.engine == MongoDB {
            use ReadMode::*;
            let options = [
                (Primary, "仅主节点"),
                (PrimaryPreferred, "优先主节点"),
                (SecondaryPreferred, "优先从节点"),
                (Secondary, "仅从节点"),
                (Nearest, "最近节点"),
            ];
            ui.horizontal_top(|ui| {
                crate::field(
                    ui,
                    242.,
                    "副本集名称（选填）",
                    &mut p.cluster.replica_set,
                    false,
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.;
                    ui.label(
                        RichText::new("读取偏好")
                            .size(13.)
                            .color(crate::brand::muted(ui)),
                    );
                    ComboBox::from_id_salt("read_mode")
                        .width(242.)
                        .height(200.)
                        .selected_text(options.iter().find(|v| v.0 == p.cluster.read).unwrap().1)
                        .show_ui(ui, |ui| {
                            for (mode, label) in options {
                                ui.selectable_value(&mut p.cluster.read, mode, label);
                            }
                        });
                });
            });
        }
    }
}
