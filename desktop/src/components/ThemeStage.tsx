import type { CSSProperties } from "react";
import { SceneDisplay } from "./SceneDisplay";
import { WHITE, SceneKey, ThemeAccess, css } from "./themeModel";

interface Props {
  a: ThemeAccess;
  scene: SceneKey;
  boost: boolean;
}

interface TermLine {
  text: string;
  color: string;
  blink?: boolean;
}

/**
 * Hacknet OS 桌面模拟：TopBar / RAM / Display / Netmap / Terminal。
 * 框架与颜色全部来自主题字段（与 Module.drawFrame、NetworkMap 等保持一致）。
 */
export function ThemeStage({ a, scene, boost }: Props) {
  const white = css(WHITE);
  const highlight = a.colorCss("defaultHighlightColor");
  const warning = a.colorCss("warningColor");
  const tColor = a.text("terminalTextColor", boost);

  const panelStyle: CSSProperties = {
    background: a.colorCss("moduleColorBacking"),
    border: `1px solid ${a.colorCss("moduleColorSolidDefault")}`,
  };
  const bandStyle: CSSProperties = {
    background: a.colorCss("moduleColorStrong"),
    color: a.text("semiTransText", boost),
  };

  const home = a.colorCss("thisComputerNode");
  const regular = highlight;
  const shell = a.colorCss("shellColor");
  const glow = a.colorCss("connectedNodeHighlight");
  const line = a.colorCss("outlineColor");

  let lines: TermLine[];
  if (scene === "connected") {
    lines = [
      { text: "~ > connect 45.219.128.242", color: tColor },
      { text: "Connected to 终端服务器", color: tColor },
      { text: "ACCESS GRANTED", color: highlight },
    ];
  } else if (scene === "probe") {
    lines = [
      { text: "~ > probe", color: tColor },
      { text: "Open Ports Required for Crack: 3", color: highlight },
      { text: "Port 22 - ssh  [open]", color: tColor },
    ];
  } else if (scene === "cracking") {
    lines = [
      { text: "~ > sshcrack", color: tColor },
      { text: "Tracing connection... 24s", color: warning, blink: true },
      { text: "Run tracekill now!", color: warning },
    ];
  } else {
    lines = [
      { text: "~ > login", color: tColor },
      { text: "ACCESS DENIED", color: a.colorCss("brightLockedColor") },
      { text: "Connection Refused", color: a.colorCss("subtleTextColor") },
    ];
  }

  return (
    <div className="theme-os">
      <div
        className="theme-topbar"
        style={{
          background: a.colorCss("defaultTopBarColor"),
          color: a.text("topBarTextColor", boost),
        }}
      >
        <span
          className="theme-topbar-icons"
          style={{ color: a.text("topBarIconsColor", boost) }}
        >
          ⚙ ▣ ▤
        </span>
        <span className="theme-logo" style={{ color: a.text("topBarIconsColor", boost) }}>
          HACKNET
        </span>
        <span style={{ flex: 1 }} />
        {scene === "cracking" && (
          <span className="theme-trace-flag theme-blink" style={{ color: warning }}>
            TRACE ACTIVE
          </span>
        )}
        <span>位置: 终端服务器 @ 45.219.128.242</span>
        <span>22:41</span>
      </div>

      <div className="theme-os-body">
        <div className="theme-ram" style={panelStyle}>
          <div className="theme-ram-head" style={{ color: tColor }}>
            RAM
          </div>
          <div
            className="theme-ram-track"
            style={{ background: a.colorCss("indentBackgroundColor") }}
          >
            <div
              className="theme-ram-fill"
              style={{ background: "rgb(60,60,67)", height: "62%" }}
            />
          </div>
          <div className="theme-ram-pct" style={{ color: white }}>
            48/64
          </div>
        </div>

        <div className="theme-display" style={panelStyle}>
          <div className="theme-module-bar" style={bandStyle}>
            <span>DISPLAY</span>
            <span>—</span>
          </div>
          <div className="theme-module-body">
            <SceneDisplay a={a} scene={scene} boost={boost} />
          </div>
        </div>

        <div className="theme-netmap" style={panelStyle}>
          <div className="theme-module-bar" style={bandStyle}>
            <span>NETMAP</span>
            <span>—</span>
          </div>
          <div className="theme-netmap-body">
            <svg
              className="theme-netmap-svg"
              viewBox="0 0 340 140"
              preserveAspectRatio="xMidYMid meet"
            >
              <g stroke={line} strokeWidth="1.4">
                <line x1="40" y1="78" x2="100" y2="36" />
                <line x1="100" y1="36" x2="132" y2="92" />
                <line x1="100" y1="36" x2="210" y2="58" />
                <line x1="40" y1="78" x2="62" y2="118" />
                <line x1="132" y1="92" x2="270" y2="100" />
                <line x1="210" y1="58" x2="270" y2="100" />
                <line x1="40" y1="78" x2="132" y2="92" />
              </g>
              <circle cx="40" cy="78" r="12" fill="none" stroke={home} strokeWidth="1.2" opacity="0.5" />
              <circle cx="40" cy="78" r="8" fill={home} stroke={home} strokeWidth="1.5" />
              <circle cx="100" cy="36" r="6" fill={regular} stroke={regular} strokeWidth="1.5" />
              <circle cx="132" cy="92" r="6" fill={regular} stroke={regular} strokeWidth="1.5" />
              <circle cx="62" cy="118" r="6" fill={shell} stroke={shell} strokeWidth="1.5" />
              <circle cx="270" cy="100" r="6" fill={regular} stroke={home} strokeWidth="1.5" />
              <circle cx="210" cy="58" r="13" fill="none" stroke={glow} strokeWidth="2.4" />
              <circle cx="210" cy="58" r="7" fill="#ffffff" stroke={glow} strokeWidth="2" />
            </svg>
            <div
              className="theme-tooltip"
              style={{
                background: a.colorCss("netmapToolTipBackground"),
                color: a.text("netmapToolTipColor", boost),
              }}
            >
              终端服务器 · 45.219.128.242
            </div>
          </div>
          <div className="theme-netmap-legend">
            <span className="theme-legend-item">
              <i style={{ background: home }} />
              thisComputerNode
            </span>
            <span className="theme-legend-item">
              <i style={{ background: regular }} />
              普通主机
            </span>
            <span className="theme-legend-item">
              <i style={{ background: shell }} />
              shellColor
            </span>
            <span className="theme-legend-item">
              <i style={{ background: glow }} />
              连接光晕
            </span>
            <span className="theme-legend-item">
              <i style={{ background: line }} />
              outlineColor
            </span>
          </div>
        </div>

        <div className="theme-terminal" style={panelStyle}>
          <div className="theme-module-bar" style={bandStyle}>
            <span>TERMINAL</span>
            <span>—</span>
          </div>
          <div className="theme-terminal-body" style={{ color: tColor }}>
            {lines.map((l, i) => (
              <div key={i} className={l.blink ? "theme-blink" : undefined} style={{ color: l.color }}>
                {l.text}
              </div>
            ))}
            <div style={{ color: white }}>
              ~ <span style={{ color: highlight }}>{">"}</span> _
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
