import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api";
import type {
  ActionAttr,
  ActionCatalog,
  ActionGraph,
  ActionItem,
  ActionModel,
  ActionOp,
  ConditionItem,
  TagCatalogItem,
} from "../types";
import { ActionGraphView } from "./ActionGraphView";

interface Props {
  rel: string;
  text: string;
  onApply: (newText: string) => void;
  onOpenSource: (line: number, col: number) => void;
  /** 打开工程内其它文件（节点图里的文件引用 / 外部 flag 来源）。 */
  onOpenExternal?: (file: string, line: number, col: number) => void;
  onError: (msg: string) => void;
}

const TAG_RE = /^[A-Za-z_][\w.\-:]*$/;

function AttrInput({ attr, onCommit }: { attr: ActionAttr; onCommit: (v: string) => void }) {
  const [val, setVal] = useState(attr.value);
  useEffect(() => setVal(attr.value), [attr.value]);
  const commit = (v: string) => {
    if (v !== attr.value) onCommit(v);
  };
  if (attr.values && attr.values.length > 0) {
    return (
      <select
        value={val}
        onChange={(e) => {
          setVal(e.target.value);
          commit(e.target.value);
        }}
      >
        <option value="">（空）</option>
        {attr.values.map((v) => (
          <option key={v} value={v}>
            {v}
          </option>
        ))}
      </select>
    );
  }
  if (attr.ty === "bool") {
    return (
      <select
        value={val.trim().toLowerCase() === "true" || val.trim() === "1" ? "true" : "false"}
        onChange={(e) => {
          setVal(e.target.value);
          commit(e.target.value);
        }}
      >
        <option value="true">true</option>
        <option value="false">false</option>
      </select>
    );
  }
  return (
    <input
      type="text"
      value={val}
      spellCheck={false}
      placeholder={attr.default ?? ""}
      title={attr.docs || attr.name}
      onChange={(e) => setVal(e.target.value)}
      onBlur={() => commit(val)}
      onKeyDown={(e) => {
        if (e.key === "Enter") (e.target as HTMLInputElement).blur();
        if (e.key === "Escape") setVal(attr.value);
      }}
    />
  );
}

function attrSummary(item: { attrs: ActionAttr[] }): string {
  const parts = item.attrs
    .filter((a) => a.present && a.value !== "")
    .filter((a) => a.name !== "Delay" && a.name !== "DelayHost")
    .slice(0, 3)
    .map((a) => `${a.name}=${a.value}`);
  return parts.join("  ");
}

function TagPicker({
  items,
  placeholder,
  onPick,
  onCancel,
}: {
  items: TagCatalogItem[];
  placeholder: string;
  onPick: (tag: string) => void;
  onCancel: () => void;
}) {
  const [q, setQ] = useState("");
  const filtered = useMemo(() => {
    const needle = q.trim().toLowerCase();
    if (!needle) return items;
    return items.filter(
      (it) => it.tag.toLowerCase().includes(needle) || it.docs.toLowerCase().includes(needle),
    );
  }, [items, q]);
  const custom = q.trim();
  const customOk = custom.length > 0 && TAG_RE.test(custom) && !items.some((it) => it.tag === custom);
  return (
    <div className="act-picker">
      <div className="act-picker-head">
        <input
          autoFocus
          value={q}
          spellCheck={false}
          placeholder={placeholder}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") onCancel();
            if (e.key === "Enter" && filtered.length > 0) onPick(filtered[0].tag);
          }}
        />
        <button className="mini-btn" onClick={onCancel}>
          取消
        </button>
      </div>
      <div className="act-picker-list">
        {filtered.map((it) => (
          <button key={it.tag} className="act-picker-item" onClick={() => onPick(it.tag)} title={it.docs}>
            <span className="act-picker-tag">{it.tag}</span>
            {it.from_mod && <span className="act-chip mod">模组</span>}
            <span className="act-picker-docs">{it.docs}</span>
          </button>
        ))}
        {filtered.length === 0 && !customOk && <div className="dim act-picker-empty">没有匹配的已注册标签</div>}
        {customOk && (
          <button className="act-picker-item custom" onClick={() => onPick(custom)}>
            <span className="act-picker-tag">&lt;{custom}&gt;</span>
            <span className="act-picker-docs">使用自定义标签（游戏可能不识别）</span>
          </button>
        )}
      </div>
    </div>
  );
}

export function ActionEditor({ rel, text, onApply, onOpenSource, onOpenExternal, onError }: Props) {
  const [model, setModel] = useState<ActionModel | null>(null);
  const [catalog, setCatalog] = useState<ActionCatalog | null>(null);
  const [view, setView] = useState<"form" | "graph">("form");
  const [graph, setGraph] = useState<ActionGraph | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [addingCond, setAddingCond] = useState(false);
  const [addingAction, setAddingAction] = useState<number | null>(null);
  const [drag, setDrag] = useState<{ c: number; a: number } | null>(null);
  const [dragOver, setDragOver] = useState<{ c: number; a: number } | null>(null);
  const textRef = useRef(text);
  textRef.current = text;

  useEffect(() => {
    let cancelled = false;
    const timer = window.setTimeout(() => {
      api
        .actionModel(rel, text)
        .then((m) => {
          if (cancelled) return;
          setModel(m);
          setLoading(false);
        })
        .catch((e) => {
          if (cancelled) return;
          setLoading(false);
          onError(String(e));
        });
    }, 160);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rel, text]);

  useEffect(() => {
    let cancelled = false;
    api
      .actionCatalog()
      .then((c) => {
        if (!cancelled) setCatalog(c);
      })
      .catch(() => {
        /* 目录加载失败仍可编辑已有内容 */
      });
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rel]);

  // 节点图：切到「节点图」视图时按当前缓冲区重算（与表单共享同一份文本）。
  useEffect(() => {
    if (view !== "graph") return;
    let cancelled = false;
    const timer = window.setTimeout(() => {
      api
        .actionGraph(rel, text)
        .then((g) => {
          if (!cancelled) setGraph(g);
        })
        .catch((e) => {
          if (!cancelled) onError(String(e));
        });
    }, 120);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view, rel, text]);

  const runOp = async (op: ActionOp): Promise<boolean> => {
    if (busy) return false;
    setBusy(true);
    try {
      const res = await api.actionEdit(rel, textRef.current, op);
      textRef.current = res.text;
      setModel(res.model);
      onApply(res.text);
      return true;
    } catch (e) {
      onError(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  };

  const toggle = (c: number, a: number) => {
    const key = `${c}:${a}`;
    setExpanded((e) => ({ ...e, [key]: !e[key] }));
  };

  const moveAction = (c: number, a: number, delta: number) => {
    const cond = model?.conditions[c];
    if (!cond) return;
    const to = a + delta;
    if (to < 0 || to >= cond.actions.length) return;
    void runOp({ kind: "move_action", condition: c, from: a, to });
  };

  const moveCond = (c: number, delta: number) => {
    if (!model) return;
    const to = c + delta;
    if (to < 0 || to >= model.conditions.length) return;
    void runOp({ kind: "move_condition", from: c, to });
  };

  if (!model) {
    return <div className="empty-hint">{loading ? "正在解析条件动作…" : "无法读取条件动作"}</div>;
  }

  const totalActions = model.conditions.reduce((n, c) => n + c.actions.length, 0);

  return (
    <div className="form-panel act-panel">
      <div className="form-head">
        <div>
          <b>{model.file}</b>
          <span className="dim">
            {" "}
            · 条件动作 · {model.conditions.length} 个触发器 · {totalActions} 个动作
            {busy && " · 提交中…"}
          </span>
        </div>
        <div className="act-head-right">
          <div className="act-view-seg">
            <button
              className={view === "form" ? "active" : ""}
              title="表单编辑"
              onClick={() => setView("form")}
            >
              表单
            </button>
            <button
              className={view === "graph" ? "active" : ""}
              title="条件 → 动作节点图（flag / 文件引用连线）"
              onClick={() => setView("graph")}
            >
              节点图
            </button>
          </div>
          <span className="dim">
            {view === "graph"
              ? "点击卡片跳到源码行；点击 flag 或连线高亮相关读写；↗ 打开被引用的文件。"
              : "拖拽动作行或使用 ▲▼ 排序；属性失焦即提交，修改进入未保存缓冲区（Ctrl+S 写盘）。"}
          </span>
        </div>
      </div>
      {model.note && <div className="warn-strip">{model.note}</div>}
      {!model.root_present && (
        <div className="panel-error">
          根元素是 &lt;{model.root_tag}&gt;，游戏需要 &lt;ConditionalActions&gt;；请切到源码模式修复根标签。
        </div>
      )}

      {view === "graph" ? (
        graph ? (
          <ActionGraphView
            graph={graph}
            onOpenSource={(line, col) => onOpenSource(line, col)}
            onOpenExternal={onOpenExternal}
          />
        ) : (
          <div className="empty-hint">正在绘制节点图…</div>
        )
      ) : (
        <>
      {model.conditions.length === 0 && (
        <div className="empty-hint">这个条件动作文件还没有任何触发器，点击下方「＋ 添加条件」开始。</div>
      )}

      {model.conditions.map((cond, ci) => (
        <ConditionCard
          key={`${ci}:${cond.span.byte_start}`}
          cond={cond}
          ci={ci}
          total={model.conditions.length}
          busy={busy}
          expanded={expanded}
          drag={drag}
          dragOver={dragOver}
          addingAction={addingAction}
          catalog={catalog}
          onSetCondAttr={(attr, value) =>
            void runOp({ kind: "set_attr", condition: ci, action: null, attr, value })
          }
          onSetActionAttr={(ai, attr, value) =>
            void runOp({ kind: "set_attr", condition: ci, action: ai, attr, value })
          }
          onToggle={(ai) => toggle(ci, ai)}
          onMoveCond={(d) => moveCond(ci, d)}
          onMoveAction={(ai, d) => moveAction(ci, ai, d)}
          onRemoveCond={() => {
            if (window.confirm(`删除条件 <${cond.tag}> 及其下 ${cond.actions.length} 个动作？`)) {
              void runOp({ kind: "remove_condition", condition: ci });
            }
          }}
          onRemoveAction={(ai) => {
            if (window.confirm(`删除动作 <${cond.actions[ai]?.tag}>？`)) {
              void runOp({ kind: "remove_action", condition: ci, action: ai });
            }
          }}
          onOpenSource={(line) => onOpenSource(line, 1)}
          onStartAdd={() => setAddingAction(ci)}
          onCancelAdd={() => setAddingAction(null)}
          onAddAction={(tag) => {
            void runOp({ kind: "add_action", condition: ci, tag }).then((ok) => {
              if (!ok) return;
              setAddingAction(null);
              const nextIndex = cond.actions.length;
              setExpanded((e) => ({ ...e, [`${ci}:${nextIndex}`]: true }));
            });
          }}
          onDragStart={(ai) => setDrag({ c: ci, a: ai })}
          onDragOverAction={(ai) => setDragOver({ c: ci, a: ai })}
          onDropAction={(ai) => {
            if (drag && drag.c === ci && drag.a !== ai) {
              void runOp({ kind: "move_action", condition: ci, from: drag.a, to: ai });
            }
            setDrag(null);
            setDragOver(null);
          }}
          onDragEnd={() => {
            setDrag(null);
            setDragOver(null);
          }}
        />
      ))}

      <div className="act-footer">
        {addingCond ? (
          <TagPicker
            items={catalog?.conditions ?? []}
            placeholder="搜索条件标签，例如 Instantly / HasFlags / OnConnect…"
            onPick={(tag) => {
              void runOp({ kind: "add_condition", tag }).then((ok) => {
                if (ok) setAddingCond(false);
              });
            }}
            onCancel={() => setAddingCond(false)}
          />
        ) : (
          <button className="primary-btn small" onClick={() => setAddingCond(true)}>
            ＋ 添加条件
          </button>
        )}
      </div>
        </>
      )}
    </div>
  );
}

interface CondProps {
  cond: ConditionItem;
  ci: number;
  total: number;
  busy: boolean;
  expanded: Record<string, boolean>;
  drag: { c: number; a: number } | null;
  dragOver: { c: number; a: number } | null;
  addingAction: number | null;
  catalog: ActionCatalog | null;
  onSetCondAttr: (attr: string, value: string) => void;
  onSetActionAttr: (ai: number, attr: string, value: string) => void;
  onToggle: (ai: number) => void;
  onMoveCond: (delta: number) => void;
  onMoveAction: (ai: number, delta: number) => void;
  onRemoveCond: () => void;
  onRemoveAction: (ai: number) => void;
  onOpenSource: (line: number) => void;
  onStartAdd: () => void;
  onCancelAdd: () => void;
  onAddAction: (tag: string) => void;
  onDragStart: (ai: number) => void;
  onDragOverAction: (ai: number) => void;
  onDropAction: (ai: number) => void;
  onDragEnd: () => void;
}

function ConditionCard(props: CondProps) {
  const {
    cond,
    ci,
    total,
    busy,
    expanded,
    drag,
    dragOver,
    addingAction,
    catalog,
    onOpenSource,
  } = props;
  const presentAttrs = cond.attrs.filter((a) => a.present);
  const [openAttrs, setOpenAttrs] = useState(presentAttrs.length > 0);
  return (
    <section className={`act-cond ${cond.known ? "" : "unknown"}`}>
      <header className="act-cond-head">
        <div className="act-cond-title">
          <span className="act-idx">{ci + 1}</span>
          <span className="act-tag">{cond.tag}</span>
          {cond.from_mod && <span className="act-chip mod">模组</span>}
          {!cond.known && <span className="act-chip warn">未注册条件</span>}
          <span className="dim act-count">
            {cond.actions.length} 个动作{presentAttrs.length > 0 ? ` · ${presentAttrs.length} 个条件属性` : ""}
          </span>
        </div>
        <div className="act-cond-tools">
          {presentAttrs.length > 0 && (
            <button className="mini-btn" onClick={() => setOpenAttrs((v) => !v)} title="条件属性">
              {openAttrs ? "收起属性" : `属性 (${presentAttrs.length})`}
            </button>
          )}
          <button
            className="mini-btn"
            disabled={ci === 0 || busy}
            title="上移条件（判定顺序）"
            onClick={() => props.onMoveCond(-1)}
          >
            ▲
          </button>
          <button
            className="mini-btn"
            disabled={ci >= total - 1 || busy}
            title="下移条件（判定顺序）"
            onClick={() => props.onMoveCond(1)}
          >
            ▼
          </button>
          <button className="mini-btn" title="在源码中定位" onClick={() => onOpenSource(cond.span.line_start)}>
            L{cond.span.line_start}
          </button>
          <button className="mini-btn danger" title="删除条件" onClick={props.onRemoveCond}>
            ✕
          </button>
        </div>
      </header>
      {cond.docs && <div className="act-docs">{cond.docs}</div>}
      {!cond.known && (
        <div className="warn-strip">
          条件 &lt;{cond.tag}&gt; 不在游戏注册表或模组声明中，反序列化会失败（请在源码模式修正或安装对应模组）。
        </div>
      )}
      {!cond.known && openAttrs && presentAttrs.length > 0 && renderCondAttrs(props)}
      {cond.known && presentAttrs.length > 0 && (presentAttrs.length <= 4 || openAttrs) && renderCondAttrs(props)}
      {cond.known &&
        presentAttrs.length <= 4 &&
        // 允许为条件补充可选属性（例如 OnConnect 的 needsMissionComplete / requiredFlags）
        cond.attrs.some((a) => !a.present && a.known) && (
          <div className="act-cond-attrs-inline">
            <div className="act-attr-add-only">
              <select
                value=""
                onChange={(e) => {
                  const name = e.target.value;
                  if (!name) return;
                  const spec = cond.attrs.find((a) => a.name === name);
                  const init = spec?.default ?? (spec?.ty === "bool" ? "true" : "");
                  props.onSetCondAttr(name, init);
                }}
              >
                <option value="">＋ 添加条件属性…</option>
                {cond.attrs
                  .filter((a) => !a.present && a.known)
                  .map((a) => (
                    <option key={a.name} value={a.name}>
                      {a.name}
                      {a.required ? " *" : ""} ({a.ty || "string"})
                    </option>
                  ))}
              </select>
            </div>
          </div>
        )}

      <div className="act-list">
        {cond.actions.length === 0 && <div className="dim act-empty-actions">这个条件下没有动作</div>}
        {cond.actions.map((act, ai) => (
          <ActionRow
            key={`${ai}:${act.span.byte_start}`}
            act={act}
            ci={ci}
            ai={ai}
            total={cond.actions.length}
            busy={busy}
            expanded={!!expanded[`${ci}:${ai}`]}
            dragging={drag?.c === ci && drag?.a === ai}
            dragOver={dragOver?.c === ci && dragOver?.a === ai}
            onSetAttr={(attr, value) => props.onSetActionAttr(ai, attr, value)}
            onToggle={() => props.onToggle(ai)}
            onMove={(d) => props.onMoveAction(ai, d)}
            onRemove={() => props.onRemoveAction(ai)}
            onOpenSource={() => onOpenSource(act.span.line_start)}
            onDragStart={() => props.onDragStart(ai)}
            onDragOver={() => props.onDragOverAction(ai)}
            onDrop={() => props.onDropAction(ai)}
            onDragEnd={props.onDragEnd}
          />
        ))}
      </div>

      <div className="act-cond-foot">
        {addingAction === ci ? (
          <TagPicker
            items={catalog?.actions ?? []}
            placeholder="搜索动作标签，例如 RunFunction / AddAsset / CrashComputer…"
            onPick={props.onAddAction}
            onCancel={props.onCancelAdd}
          />
        ) : (
          <button className="ghost-btn small" disabled={busy} onClick={props.onStartAdd}>
            ＋ 添加动作
          </button>
        )}
      </div>
    </section>
  );
}

function renderCondAttrs(props: CondProps) {
  const { cond } = props;
  return (
    <div className="act-attrs act-cond-attrs">
      {cond.attrs
        .filter((a) => a.present)
        .map((a) => (
          <div className={`act-attr ${a.required ? "required" : ""}`} key={a.name}>
            <label title={a.docs || a.name}>
              {a.name}
              {a.required && <span className="req-star">*</span>}
            </label>
            <div className="act-attr-control">
              <AttrInput attr={a} onCommit={(v) => props.onSetCondAttr(a.name, v)} />
              <button className="act-attr-del" title="移除属性" onClick={() => props.onSetCondAttr(a.name, "")}>
                ×
              </button>
            </div>
            {a.docs && <div className="act-attr-docs">{a.docs}</div>}
          </div>
        ))}
    </div>
  );
}

interface RowProps {
  act: ActionItem;
  ci: number;
  ai: number;
  total: number;
  busy: boolean;
  expanded: boolean;
  dragging: boolean;
  dragOver: boolean;
  onSetAttr: (attr: string, value: string) => void;
  onToggle: () => void;
  onMove: (delta: number) => void;
  onRemove: () => void;
  onOpenSource: () => void;
  onDragStart: () => void;
  onDragOver: () => void;
  onDrop: () => void;
  onDragEnd: () => void;
}

function ActionRow(props: RowProps) {
  const { act, ai, total, busy, expanded, dragging, dragOver } = props;
  const delay = act.delay?.trim() ?? "";
  const showDelay = delay !== "" && delay !== "0";
  return (
    <div
      className={`act-row ${expanded ? "expanded" : ""} ${dragging ? "dragging" : ""} ${
        dragOver ? "drag-over" : ""
      } ${act.known ? "" : "unknown"}`}
      draggable={!busy}
      onDragStart={(e) => {
        e.dataTransfer.effectAllowed = "move";
        e.dataTransfer.setData("text/plain", `${props.ci}:${ai}`);
        props.onDragStart();
      }}
      onDragOver={(e) => {
        e.preventDefault();
        e.dataTransfer.dropEffect = "move";
        props.onDragOver();
      }}
      onDrop={(e) => {
        e.preventDefault();
        props.onDrop();
      }}
      onDragEnd={props.onDragEnd}
    >
      <div className="act-row-head">
        <span className="act-grip" title="拖拽排序">
          ⋮⋮
        </span>
        <span className="act-row-no">{ai + 1}</span>
        <button className="act-row-main" onClick={props.onToggle} title={expanded ? "收起属性" : "展开编辑属性"}>
          <span className="act-tag">{act.tag}</span>
          {act.from_mod && <span className="act-chip mod">模组</span>}
          {!act.known && <span className="act-chip warn">未注册</span>}
          {showDelay && <span className="act-chip delay">⏱ {delay}</span>}
          {act.delay_host && <span className="act-chip host">@{act.delay_host}</span>}
          <span className="act-summary">{attrSummary(act)}</span>
          <span className="act-caret">{expanded ? "▾" : "▸"}</span>
        </button>
        <div className="act-row-tools">
          <button
            className="mini-btn"
            disabled={ai === 0 || busy}
            title="上移动作"
            onClick={(e) => {
              e.stopPropagation();
              props.onMove(-1);
            }}
          >
            ▲
          </button>
          <button
            className="mini-btn"
            disabled={ai >= total - 1 || busy}
            title="下移动作"
            onClick={(e) => {
              e.stopPropagation();
              props.onMove(1);
            }}
          >
            ▼
          </button>
          <button
            className="mini-btn"
            title="在源码中定位"
            onClick={(e) => {
              e.stopPropagation();
              props.onOpenSource();
            }}
          >
            L{act.span.line_start}
          </button>
          <button
            className="mini-btn danger"
            title="删除动作"
            onClick={(e) => {
              e.stopPropagation();
              props.onRemove();
            }}
          >
            ✕
          </button>
        </div>
      </div>
      {expanded && (
        <div className="act-row-body">
          {!act.known && (
            <div className="warn-strip">
              动作 &lt;{act.tag}&gt; 不在 SerializableAction 注册表或模组声明中，加载时会抛
              “Unexpected end of file!”。
            </div>
          )}
          {act.docs && <div className="act-docs">{act.docs}</div>}
          <div className="act-attrs-grid">
            {act.attrs
              .filter((a) => a.present)
              .map((a) => (
                <div className={`act-attr ${a.required ? "required" : ""} ${a.known ? "" : "unknown"}`} key={a.name}>
                  <label title={a.docs || a.name}>
                    {a.name}
                    {a.required && <span className="req-star">*</span>}
                    {!a.known && <span className="act-chip warn">未声明</span>}
                    {a.from_mod && <span className="act-chip mod">模组</span>}
                  </label>
                  <div className="act-attr-control">
                    <AttrInput attr={a} onCommit={(v) => props.onSetAttr(a.name, v)} />
                    <button className="act-attr-del" title="移除属性" onClick={() => props.onSetAttr(a.name, "")}>
                      ×
                    </button>
                  </div>
                  {a.docs && <div className="act-attr-docs">{a.docs}</div>}
                </div>
              ))}
          </div>
          {act.attrs.some((a) => !a.present && a.known) && (
            <div className="act-add-attr">
              <select
                value=""
                onChange={(e) => {
                  const name = e.target.value;
                  if (!name) return;
                  const spec = act.attrs.find((a) => a.name === name);
                  const init = spec?.default ?? (spec?.ty === "bool" ? "true" : "");
                  props.onSetAttr(name, init);
                }}
              >
                <option value="">＋ 添加属性…</option>
                {act.attrs
                  .filter((a) => !a.present && a.known)
                  .map((a) => (
                    <option key={a.name} value={a.name}>
                      {a.name}
                      {a.required ? " *" : ""} ({a.ty || "string"})
                      {a.default != null ? ` · 默认 ${a.default}` : ""}
                    </option>
                  ))}
              </select>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
