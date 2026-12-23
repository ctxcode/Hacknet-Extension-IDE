import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../api";
import type { FormField, FormModel, TextEdit } from "../types";

interface Props {
  rel: string;
  text: string;
  onApply: (newText: string, edits: TextEdit[], field: string) => void;
  onOpenSource: (line: number, col: number) => void;
  onError: (msg: string) => void;
}

const KIND_LABELS: Record<string, string> = {
  extension_info: "扩展清单",
  node: "节点",
  mission: "任务",
  theme: "主题",
  people: "人物",
};

/** 需要多行输入的元素名（正文/描述/备注）。 */
const MULTILINE = ["body", "Description", "WorkshopDescription", "Notes", "note"];

export function FormPanel({ rel, text, onApply, onOpenSource, onError }: Props) {
  const [model, setModel] = useState<FormModel | null>(null);
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [committing, setCommitting] = useState<string>("");
  const textRef = useRef(text);
  textRef.current = text;
  const draftsRef = useRef(drafts);
  draftsRef.current = drafts;
  const committingRef = useRef("");

  useEffect(() => {
    committingRef.current = committing;
  }, [committing]);

  useEffect(() => {
    let cancelled = false;
    const timer = window.setTimeout(() => {
      api
        .docForm(rel, text)
        .then((m) => {
          if (cancelled) return;
          setModel(m);
          const next: Record<string, string> = {};
          for (const f of m.fields) next[f.key] = f.value;
          setDrafts(next);
        })
        .catch((e) => onError(String(e)));
    }, 220);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [text, rel]);

  const applyValue = async (field: FormField, value: string) => {
    if (value === field.value) return;
    committingRef.current = field.key;
    setCommitting(field.key);
    try {
      const res = await api.docFormUpdate(rel, textRef.current, field.key, value);
      if (res.edits.length > 0) {
        onApply(res.text, res.edits, field.key);
      }
    } catch (e) {
      onError(String(e));
      setDrafts((d) => ({ ...d, [field.key]: field.value }));
    } finally {
      committingRef.current = "";
      setCommitting("");
    }
  };

  const commit = (field: FormField) => {
    void applyValue(field, draftsRef.current[field.key] ?? "");
  };

  const grouped = useMemo(() => {
    if (!model) return [];
    const byKey = new Map(model.fields.map((f) => [f.key, f]));
    const used = new Set<string>();
    const groups = model.groups
      .map((g) => {
        const fields = g.keys
          .map((k) => byKey.get(k))
          .filter((f): f is FormField => !!f);
        fields.forEach((f) => used.add(f.key));
        return { title: g.title, fields };
      })
      .filter((g) => g.fields.length > 0);
    const rest = model.fields.filter((f) => !used.has(f.key));
    if (rest.length) groups.push({ title: "其他字段", fields: rest });
    return groups;
  }, [model]);

  if (!model) return <div className="empty-hint">正在读取表单…</div>;
  if (!model.root_present) {
    return (
      <div className="panel-error">
        当前文件缺少 &lt;{model.root_tag}&gt; 根元素，无法以表单编辑；请在源码模式修复。
      </div>
    );
  }

  return (
    <div className="form-panel">
      <div className="form-head">
        <div>
          <b>{model.file}</b>
          <span className="dim">
            {" "}
            · {KIND_LABELS[model.kind] ?? model.kind} · {model.fields.filter((f) => f.present).length}/
            {model.fields.length} 个字段已写入
          </span>
        </div>
        <div className="dim">修改后失焦即提交：后端返回最小 TextEdit，与源码双向同步（同一撤销栈）。</div>
      </div>
      {model.note && <div className="warn-strip">{model.note}</div>}
      {model.unknown_children.length > 0 && (
        <div className="warn-strip">
          游戏不会读取这些子元素：{model.unknown_children.join(", ")}
        </div>
      )}
      {grouped.map((g) => (
        <section className="form-group" key={g.title}>
          <h3>{g.title}</h3>
          <div className="form-grid">
            {g.fields.map((f) => {
              const val = drafts[f.key] ?? "";
              const isBool = f.ty === "bool";
              const multiline = MULTILINE.some((k) => f.key.endsWith(k));
              return (
                <div className={`form-field ${f.required ? "required" : ""} ${f.present ? "" : "absent"}`} key={f.key}>
                  <div className="form-label-row">
                    <label htmlFor={`f-${f.key}`}>
                      {f.key}
                      {f.required && <span className="req-star" title="必填">*</span>}
                    </label>
                    <span className="field-flags">
                      <span className="ty-chip">{f.ty}</span>
                      {!f.present && <span className="absent-chip">未写入 · 默认 {f.default ?? "空"}</span>}
                      {f.span && (
                        <button
                          className="link-btn"
                          onClick={() => onOpenSource(f.span!.line_start, 1)}
                          title="定位到源码"
                        >
                          L{f.span.line_start}
                        </button>
                      )}
                    </span>
                  </div>
                  <div className="form-control">
                    {f.values ? (
                      <select
                        id={`f-${f.key}`}
                        value={val}
                        onChange={(e) => {
                          const nv = e.target.value;
                          setDrafts((d) => ({ ...d, [f.key]: nv }));
                          draftsRef.current = { ...draftsRef.current, [f.key]: nv };
                          void applyValue(f, nv);
                        }}
                      >
                        <option value="">（空）</option>
                        {f.values.map((v) => <option key={v} value={v}>{v}</option>)}
                      </select>
                    ) : isBool ? (
                      <select
                        id={`f-${f.key}`}
                        value={val === "true" ? "true" : "false"}
                        title={f.value_hints?.[val === "true" ? "true" : "false"] ?? ""}
                        onChange={(e) => {
                          const nv = e.target.value;
                          setDrafts((d) => ({ ...d, [f.key]: nv }));
                          draftsRef.current = { ...draftsRef.current, [f.key]: nv };
                          void applyValue(f, nv);
                        }}
                      >
                        <option value="true">
                          {f.value_hints?.true ? `true — ${f.value_hints.true}` : "true"}
                        </option>
                        <option value="false">
                          {f.value_hints?.false ? `false — ${f.value_hints.false}` : "false"}
                        </option>
                      </select>
                    ) : multiline ? (
                      <textarea
                        id={`f-${f.key}`}
                        rows={3}
                        value={val}
                        onChange={(e) => setDrafts((d) => ({ ...d, [f.key]: e.target.value }))}
                        onBlur={() => commit(f)}
                      />
                    ) : (
                      <input
                        id={`f-${f.key}`}
                        type="text"
                        value={val}
                        onChange={(e) => setDrafts((d) => ({ ...d, [f.key]: e.target.value }))}
                        onBlur={() => commit(f)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") (e.target as HTMLInputElement).blur();
                        }}
                        placeholder={f.default ?? ""}
                      />
                    )}
                    {committing === f.key && <span className="dim committing">提交中…</span>}
                  </div>
                  {f.value_hints?.[val === "true" ? "true" : val] && (isBool || !!f.values) && (
                    <div className="field-value-hint">
                      <b>{val === "true" ? "true" : val}</b>
                      {f.value_hints[val === "true" ? "true" : val]}
                    </div>
                  )}
                  {f.risk && <div className="field-risk">⚠ {f.risk}</div>}
                  <div className="field-docs">{f.docs}</div>
                  {f.sources.length > 0 && (
                    <div className="field-sources">
                      {f.sources.slice(0, 2).map((s) => <code key={s} className="src-ref">{s}</code>)}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </section>
      ))}
    </div>
  );
}
