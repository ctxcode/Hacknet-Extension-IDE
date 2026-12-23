import { useEffect, useRef, useState } from "react";
import type { ModAnalysis, ModDll, ModXmlTag } from "../types";
import { HSplitter } from "./HSplitter";

const LIST_H_KEY = "hnx.mods.listH";
const LIST_H_DEFAULT = 168;

function readListHeight(): number {
  try {
    const v = Number(localStorage.getItem(LIST_H_KEY));
    if (Number.isFinite(v) && v >= 90) return v;
  } catch {
    /* 读取失败用默认值 */
  }
  return LIST_H_DEFAULT;
}

interface Props {
  mods: ModAnalysis | null;
  /** 从资源树点击 DLL 时选中的路径；为空时默认选中第一个模组。 */
  selectedPath: string | null;
  onSelect: (path: string) => void;
}

function formatSize(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${bytes} B`;
}

function TagCard({ tag }: { tag: ModXmlTag }) {
  return (
    <div className="mod-tag-card">
      <div className="mod-tag-head">
        <code className="mod-tag-name">&lt;{tag.tag}&gt;</code>
        <span className="mod-kind-pill">{tag.kind}</span>
        <span className="mod-dim">{tag.class}</span>
      </div>
      <div className="mod-tag-desc">{tag.description}</div>
      {tag.attrs.length > 0 ? (
        <table className="mod-table">
          <thead>
            <tr>
              <th>参数</th>
              <th>类型</th>
              <th>用法</th>
              <th>来源</th>
            </tr>
          </thead>
          <tbody>
            {tag.attrs.map((a) => (
              <tr key={`${a.name}-${a.source}`}>
                <td>
                  <code>{a.name}</code>
                </td>
                <td>{a.type_name}</td>
                <td>{a.is_content ? "元素文本（IsContent）" : `属性 ${a.name}="…"`}</td>
                <td>{a.source}</td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : (
        <div className="mod-dim">未识别到公开参数（[XMLStorage] 成员）</div>
      )}
    </div>
  );
}

function ModDetail({ mod }: { mod: ModDll }) {
  return (
    <div className="mod-detail">
      <div className="mod-detail-head">
        <div className="mod-title">
          <span className="mod-file-name">{mod.file_name}</span>
          <span className={`mod-kind-badge kind-${mod.kind}`}>{mod.kind_label}</span>
        </div>
        <div className="mod-meta">
          <span>{mod.assembly_name || "未知程序集"}</span>
          {mod.version && <span>v{mod.version}</span>}
          <span>{formatSize(mod.size)}</span>
          <span className="mod-dim">{mod.path}</span>
        </div>
        {mod.categories.length > 0 && (
          <div className="mod-cats">
            {mod.categories.map((c) => (
              <span key={c} className="mod-cat">
                {c}
              </span>
            ))}
          </div>
        )}
      </div>

      {mod.parse_error && (
        <div className="panel-error">解析失败：{mod.parse_error}（仅做了字符串扫描）</div>
      )}
      {mod.notes.length > 0 && (
        <div className="mod-notes">
          {mod.notes.map((n) => (
            <div key={n}>· {n}</div>
          ))}
        </div>
      )}

      {mod.plugins.length > 0 && (
        <section className="mod-section">
          <h4>插件入口（BepInEx）</h4>
          {mod.plugins.map((p) => (
            <div key={`${p.guid}-${p.class}`} className="mod-entry">
              <div>
                <b>{p.name || p.guid}</b>
                {p.version && <span className="mod-dim"> v{p.version}</span>}
              </div>
              <div className="mod-dim">
                GUID: <code>{p.guid}</code>
              </div>
              <div className="mod-dim">
                入口类：<code>{p.class}</code>
              </div>
            </div>
          ))}
        </section>
      )}

      <section className="mod-section">
        <h4>EXE 与代号（{mod.exes.length}）</h4>
        {mod.exes.length === 0 ? (
          <div className="mod-dim">没有识别到自定义可执行文件。</div>
        ) : (
          <table className="mod-table">
            <thead>
              <tr>
                <th>代号</th>
                <th>名称 / 类</th>
                <th>类型</th>
                <th>目标</th>
                <th>来源</th>
              </tr>
            </thead>
            <tbody>
              {mod.exes.map((e) => (
                <tr key={`${e.code}-${e.name}-${e.class}`}>
                  <td>
                    <code className="mod-exe-code">{e.code || "未识别 #代号#"}</code>
                    <div className="mod-dim">{e.description}</div>
                  </td>
                  <td>
                    <div>{e.name}</div>
                    <div className="mod-dim">{e.class}</div>
                  </td>
                  <td>
                    <span className={`mod-exe-kind kind-${e.kind}`}>{e.kind_label}</span>
                  </td>
                  <td>{e.target || <span className="mod-dim">—</span>}</td>
                  <td>{e.source}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>

      <section className="mod-section">
        <h4>端口定义（{mod.ports.length}）</h4>
        {mod.ports.length === 0 ? (
          <div className="mod-dim">没有识别到端口注册（[Port] / RegisterPort / PortRecord）。</div>
        ) : (
          <table className="mod-table">
            <thead>
              <tr>
                <th>标识 / 名称</th>
                <th>显示名</th>
                <th>端口号</th>
                <th>来源</th>
                <th>类</th>
              </tr>
            </thead>
            <tbody>
              {mod.ports.map((p, i) => (
                <tr key={`${p.name}-${p.member}-${i}`}>
                  <td>
                    <code>{p.name}</code>
                  </td>
                  <td>{p.display || <span className="mod-dim">—</span>}</td>
                  <td>{p.number != null ? p.number : <span className="mod-dim">占用端口动态分配</span>}</td>
                  <td>{p.source}</td>
                  <td className="mod-dim">{p.class}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>

      <section className="mod-section">
        <h4>XML 扩展参数（{mod.xml_tags.length} 个标签）</h4>
        {mod.xml_tags.length === 0 ? (
          <div className="mod-dim">
            没有通过 [Executable] / [Action] / [Condition] / [Goal] / [Daemon] 等特性注册 XML 元素。
          </div>
        ) : (
          <div className="mod-tag-list">
            {mod.xml_tags.map((t) => (
              <TagCard key={`${t.tag}-${t.class}`} tag={t} />
            ))}
          </div>
        )}
      </section>

      {mod.xml_storage.length > 0 && (
        <section className="mod-section">
          <h4>XMLStorage 参数（{mod.xml_storage.length}）</h4>
          <table className="mod-table">
            <thead>
              <tr>
                <th>成员</th>
                <th>类型</th>
                <th>用法</th>
                <th>类</th>
              </tr>
            </thead>
            <tbody>
              {mod.xml_storage.map((s, i) => (
                <tr key={`${s.name}-${s.class}-${i}`}>
                  <td>
                    <code>{s.name}</code>
                  </td>
                  <td>{s.type_name}</td>
                  <td>{s.is_content ? "元素文本（IsContent）" : "XML 属性"}</td>
                  <td className="mod-dim">{s.class}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}

      {mod.commands.length > 0 && (
        <section className="mod-section">
          <h4>自定义命令（{mod.commands.length}）</h4>
          <table className="mod-table">
            <thead>
              <tr>
                <th>命令</th>
                <th>自动补全</th>
                <th>区分大小写</th>
                <th>类</th>
              </tr>
            </thead>
            <tbody>
              {mod.commands.map((c, i) => (
                <tr key={`${c.name}-${c.class}-${i}`}>
                  <td>
                    <code>{c.name}</code>
                  </td>
                  <td>{c.add_autocomplete ? "是" : "否"}</td>
                  <td>{c.case_sensitive ? "是" : "否"}</td>
                  <td className="mod-dim">{c.class}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}

      {mod.options.length > 0 && (
        <section className="mod-section">
          <h4>插件选项（{mod.options.length}）</h4>
          <table className="mod-table">
            <thead>
              <tr>
                <th>XML 标签</th>
                <th>成员</th>
                <th>类</th>
              </tr>
            </thead>
            <tbody>
              {mod.options.map((o, i) => (
                <tr key={`${o.tag}-${o.member}-${i}`}>
                  <td>
                    <code>{o.tag}</code>
                  </td>
                  <td>{o.member}</td>
                  <td className="mod-dim">{o.class}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}

      {mod.features.length > 0 && (
        <section className="mod-section">
          <h4>事件 / 补丁 / 其他功能（{mod.features.length}）</h4>
          <ul className="mod-feature-list">
            {mod.features.map((f, i) => (
              <li key={`${f}-${i}`}>{f}</li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}

export function ModsPanel({ mods, selectedPath, onSelect }: Props) {
  const list = mods?.mods ?? [];
  const [internalPath, setInternalPath] = useState<string | null>(null);
  // 列表 ↔ 详情之间的横向分隔条高度（持久化，双击恢复默认）。
  const [listH, setListH] = useState(readListHeight);
  const splitRef = useRef<HTMLDivElement | null>(null);

  const applyListH = (v: number) => {
    setListH(v);
    try {
      localStorage.setItem(LIST_H_KEY, String(v));
    } catch {
      /* 存储不可用时只在本次会话生效 */
    }
  };
  const maxListH = () => Math.max(120, (splitRef.current?.clientHeight ?? 520) - 140);

  useEffect(() => {
    if (selectedPath && list.some((m) => m.path === selectedPath)) {
      setInternalPath(selectedPath);
    } else if (internalPath && !list.some((m) => m.path === internalPath)) {
      setInternalPath(null);
    }
  }, [selectedPath, list, internalPath]);

  if (!list.length) {
    return (
      <div className="mods-panel">
        <div className="toolbar">
          <span className="mode-pill">模组分析</span>
        </div>
        <div className="empty-hint">
          当前扩展还没有可识别的模组 DLL。
          <br />
          把 Pathfinder / BepInEx 模组的 <code>.dll</code> 放进扩展目录下的{" "}
          <code>Plugins</code> 文件夹，分析时会自动识别：
          <br />
          · 端口破裂器与可执行文件代号（<code>#xxx#</code>）
          <br />
          · 自定义端口（[Port] / RegisterPort / PortRecord）
          <br />
          · [Executable] / [Action] / [Condition] / [Goal] 等 XML 标签与参数（同时接入自动补全）
          <br />
          · 插件入口、命令、选项、Harmony 补丁 / 事件
        </div>
      </div>
    );
  }

  const current =
    list.find((m) => m.path === (selectedPath ?? internalPath)) ?? list[0];

  const select = (p: string) => {
    setInternalPath(p);
    onSelect(p);
  };

  return (
    <div className="mods-panel">
      <div className="toolbar">
        <span className="mode-pill">模组分析</span>
        <span className="mod-dim">
          {mods?.plugins_dir ? `扫描目录：${mods.plugins_dir}` : "Plugins 目录"}
        </span>
        <span className="mod-dim">共 {list.length} 个 DLL</span>
      </div>
      {mods && mods.warnings.length > 0 && (
        <div className="warn-strip">
          {mods.warnings.map((w) => (
            <div key={w}>{w}</div>
          ))}
        </div>
      )}
      <div className="mod-split" ref={splitRef}>
        <div className="mod-list" style={{ height: listH }}>
          {list.map((m) => (
            <button
              key={m.path}
              className={`mod-list-row ${current.path === m.path ? "active" : ""}`}
              onClick={() => select(m.path)}
              title={m.path}
            >
              <span className="mod-list-name">{m.file_name}</span>
              <span className="mod-list-sub">
                {m.kind_label}
                {m.exes.length > 0 ? ` · EXE ${m.exes.length}` : ""}
                {m.ports.length > 0 ? ` · 端口 ${m.ports.length}` : ""}
                {m.xml_tags.length > 0 ? ` · 标签 ${m.xml_tags.length}` : ""}
              </span>
            </button>
          ))}
        </div>
        <HSplitter
          value={listH}
          min={90}
          max={maxListH}
          onChange={applyListH}
          onReset={() => applyListH(LIST_H_DEFAULT)}
          title="拖动调整模组列表高度，双击恢复默认"
        />
        <div className="mod-detail-scroll">
          <ModDetail mod={current} />
        </div>
      </div>
    </div>
  );
}
