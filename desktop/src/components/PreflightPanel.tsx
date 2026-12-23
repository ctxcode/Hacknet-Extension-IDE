import { useEffect, useMemo, useState } from "react";
import { api } from "../api";
import type { ChecklistItem, ChecklistReport, Diagnostic, DocRef, EnvCheck } from "../types";
import { docForSpan } from "./DiagnosticsPanel";

interface Props {
  checklist: ChecklistReport;
  diagnostics: Diagnostic[];
  docs: DocRef[];
  /** 点击关联诊断：打开文件并跳转。 */
  onOpen: (diagnostic: Diagnostic, doc: string) => void;
  /** 看源码依据。 */
  onToast?: (msg: string, kind?: "info" | "error" | "ok") => void;
}

const STATUS_LABEL: Record<string, string> = {
  pass: "通过",
  warn: "警告",
  fail: "失败",
  skip: "跳过",
};

const STATUS_ICON: Record<string, string> = {
  pass: "✓",
  warn: "⚠",
  fail: "✖",
  skip: "–",
};

export function PreflightPanel({ checklist, diagnostics, docs, onOpen, onToast }: Props) {
  const [openId, setOpenId] = useState<string>("");
  const [env, setEnv] = useState<EnvCheck | null>(null);
  const [envLoading, setEnvLoading] = useState(false);
  const [envError, setEnvError] = useState("");

  const refreshEnv = () => {
    setEnvLoading(true);
    setEnvError("");
    api
      .environmentCheck(null)
      .then((r) => setEnv(r))
      .catch((e) => setEnvError(String(e)))
      .finally(() => setEnvLoading(false));
  };

  useEffect(() => {
    refreshEnv();
  }, []);

  const groups = useMemo(() => {
    const map = new Map<string, ChecklistItem[]>();
    for (const it of checklist.items) {
      const list = map.get(it.group) ?? [];
      list.push(it);
      map.set(it.group, list);
    }
    return Array.from(map.entries());
  }, [checklist.items]);

  const relatedOf = (codes: string[]) => diagnostics.filter((d) => codes.includes(d.code));

  return (
    <div className="preflight-panel">
      <div className={`preflight-score score-${checklist.fail > 0 ? "fail" : checklist.warn > 0 ? "warn" : "pass"}`}>
        <div className="pf-score-num">{checklist.score}</div>
        <div className="pf-score-meta">
          <div className="pf-score-title">发布前体检 · 健康分</div>
          <div className="pf-score-sub">
            <span className="pf-pass">✓ 通过 {checklist.pass}</span>
            <span className="pf-warn">⚠ 警告 {checklist.warn}</span>
            <span className="pf-fail">✖ 失败 {checklist.fail}</span>
            {checklist.skip > 0 && <span>– 跳过 {checklist.skip}</span>}
          </div>
        </div>
      </div>

      {groups.map(([group, items]) => (
        <div key={group} className="pf-group">
          <div className="section-label">{group}</div>
          {items.map((it) => {
            const expanded = openId === it.id;
            const related = relatedOf(it.diag_codes);
            return (
              <div key={it.id} className={`pf-item pf-${it.status}`}>
                <button
                  className="pf-head"
                  onClick={() => setOpenId(expanded ? "" : it.id)}
                  title={it.title}
                >
                  <span className={`pf-icon pf-icon-${it.status}`}>{STATUS_ICON[it.status]}</span>
                  <span className="pf-id">{it.id}</span>
                  <span className="pf-title">{it.title}</span>
                  <span className={`badge-sev sev-${it.status === "fail" ? "error" : it.status === "warn" ? "warning" : "info"}`}>
                    {STATUS_LABEL[it.status] ?? it.status}
                  </span>
                </button>
                {expanded && (
                  <div className="pf-body">
                    <div className="pf-detail">{it.detail}</div>
                    {related.length > 0 && (
                      <div className="pf-related">
                        {related.map((d, i) => {
                          const doc = docForSpan(docs, d.primary);
                          return (
                            <button
                              key={`${d.code}-${d.primary.byte_start}-${i}`}
                              className="pf-diag-row"
                              onClick={() => {
                                if (doc) onOpen(d, doc);
                                else onToast?.("这条诊断是工程级的，没有文件位置", "info");
                              }}
                              title={d.message}
                            >
                              <span className="badge-code">{d.code}</span>
                              <span className="pf-diag-title">{d.title}</span>
                              <span className="dim">{doc ? `${doc}:${d.primary.line_start}` : "project"}</span>
                            </button>
                          );
                        })}
                      </div>
                    )}
                    {it.sources.length > 0 && (
                      <div className="pf-sources">
                        {it.sources.map((s) => (
                          <code key={s} className="src-ref">{s}</code>
                        ))}
                      </div>
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      ))}

      <div className="pf-group">
        <div className="section-label pf-env-head">
          运行环境交叉校验
          <button className="mini-btn" onClick={refreshEnv} disabled={envLoading}>
            {envLoading ? "检测中…" : "重新检测"}
          </button>
        </div>
        {envError && <div className="panel-error">环境检测失败：{envError}</div>}
        {env && (
          <div className="pf-env">
            <div className="kv"><span>游戏目录</span><b title={env.install_dir ?? ""}>{env.game_found ? "已检测到" : "未检测到"}</b></div>
            <div className="kv"><span>DLC1</span><b className={env.dlc_installed ? "" : "warn-text"}>{env.dlc_installed ? "已安装" : "未安装"}</b></div>
            <div className="kv"><span>Pathfinder / BepInEx</span><b className={env.pathfinder_installed ? "" : "warn-text"}>{env.pathfinder_installed ? "已安装" : "未安装"}</b></div>
            <div className="kv"><span>扩展携带模组 DLL</span><b>{env.extension_mods.length ? env.extension_mods.length : "无"}</b></div>
            <div className="kv"><span>用到 DLC1 内容</span><b className={env.dlc_usages.length && !env.dlc_installed ? "warn-text" : ""}>{env.dlc_usages.length}</b></div>
            {env.extension_mods.length > 0 && (
              <div className="pf-env-detail">模组：{env.extension_mods.join("、")}</div>
            )}
            {env.dlc_usages.length > 0 && (
              <div className="pf-env-detail">DLC 占位符：{env.dlc_usages.join("、")}</div>
            )}
            {env.notes.map((n) => (
              <div key={n} className="pf-env-note">⚠ {n}</div>
            ))}
            {env.notes.length === 0 && <div className="pf-env-ok">✓ 扩展依赖与本机环境一致。</div>}
          </div>
        )}
      </div>
    </div>
  );
}
