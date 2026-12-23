import {
  BLACK,
  RED,
  WHITE,
  SceneKey,
  ThemeAccess,
  css,
  mixColor,
  scaleColor,
} from "./themeModel";

interface Props {
  a: ThemeAccess;
  scene: SceneKey;
  boost: boolean;
}

/**
 * Display 模块内容，按游戏里真实会出现的几个画面切换，
 * 方便逐个检查 locked / unlocked / brightLocked / brightUnlocked 等颜色。
 */
export function SceneDisplay({ a, scene, boost }: Props) {
  const highlight = a.colorCss("defaultHighlightColor");
  const subtle = a.colorCss("subtleTextColor");
  const unlocked = a.colorCss("unlockedColor");
  const locked = a.colorCss("lockedColor");
  const brightLocked = a.colorCss("brightLockedColor");
  const brightUnlocked = a.colorCss("brightUnlockedColor");
  const topBar = a.colorCss("defaultTopBarColor");
  const white = css(WHITE);

  if (scene === "connected") {
    return (
      <>
        <div className="theme-host-row">
          <div className="theme-host-icon" style={{ borderColor: highlight, color: highlight }}>
            ▣
          </div>
          <div>
            <div style={{ color: subtle }}>Connected to</div>
            <div style={{ color: white, fontWeight: 700 }}>终端服务器</div>
            <div style={{ color: white }}>@ 45.219.128.242</div>
          </div>
        </div>
        <div className="theme-admin-bar" style={{ background: highlight, color: "#000" }}>
          You are the Administrator of this System
        </div>
        <div className="theme-btn-list">
          <div className="theme-btn" style={{ background: subtle }}>
            Login
          </div>
          <div className="theme-btn" style={{ background: highlight }}>
            Probe System
          </div>
          <div className="theme-btn" style={{ background: highlight }}>
            View Filesystem
          </div>
          <div className="theme-btn" style={{ background: locked }}>
            Disconnect
          </div>
        </div>
        <div className="dim" style={{ color: subtle, fontSize: 10 }}>
          可用按钮 highlightColor · 不可用 subtleTextColor · Disconnect lockedColor
        </div>
      </>
    );
  }

  if (scene === "probe") {
    // 游戏 PatternDrawer：未解决用 topBarColor 打底 + shellColor * 0.3 图案
    const shell = a.col("shellColor");
    const detectedBg = `repeating-linear-gradient(45deg, ${css(scaleColor(shell, 0.3))} 0 7px, ${topBar} 7px 14px)`;
    // 已解决：Lerp(unlockedColor, Black, 0.2) 底
    const solvedBg = css(mixColor(a.col("unlockedColor"), BLACK, 0.2));
    return (
      <>
        <div className="theme-row" style={{ justifyContent: "space-between" }}>
          <span style={{ color: white, fontWeight: 700 }}>Open Ports</span>
          <span className="theme-mini-btn" style={{ color: white }}>
            ←
          </span>
        </div>
        <div style={{ color: white }}>终端服务器 @ 45.219.128.242</div>
        <div style={{ color: highlight }}>Open Ports Required for Crack: 3</div>
        <div className="theme-status-bar" style={{ background: detectedBg, color: "#fff" }}>
          Proxy Detected
        </div>
        <div className="theme-status-bar" style={{ background: solvedBg, color: highlight }}>
          Firewall Solved
        </div>
        <div className="theme-port-row" style={{ background: unlocked }}>
          <span style={{ color: "#fff" }}>Port#: 22</span>
          <span style={{ color: "#fff", opacity: 0.8 }}>- ssh</span>
          <span style={{ color: "#fff", marginLeft: "auto" }}>OPEN</span>
        </div>
        <div className="theme-port-row" style={{ background: locked }}>
          <span style={{ color: "#fff" }}>Port#: 80</span>
          <span style={{ color: "#fff", opacity: 0.8 }}>- http</span>
          <span style={{ color: "#fff", marginLeft: "auto" }}>LOCKED</span>
        </div>
        <div className="dim" style={{ color: subtle, fontSize: 10 }}>
          开放端口 unlockedColor · 未开放 lockedColor
        </div>
      </>
    );
  }

  if (scene === "cracking") {
    const blockedColor = css(mixColor(RED, a.col("brightLockedColor"), 0.7));
    const traceBar = `linear-gradient(90deg, ${locked}, ${brightLocked})`;
    return (
      <>
        <div className="theme-exe-win">
          <div
            className="theme-exe-bar"
            style={{
              background: a.colorCss("exeModuleTopBar"),
              color: a.text("exeModuleTitleText", boost),
            }}
          >
            <span>SSHCrack.exe</span>
            <span>X</span>
          </div>
          <div className="theme-exe-body">
            <div className="theme-row" style={{ color: white }}>
              Cracking <span style={{ color: brightLocked }}>62%</span>
            </div>
            <div className="theme-progress" style={{ background: locked }}>
              <div
                className="theme-progress-fill theme-blink-soft"
                style={{ width: "62%", background: traceBar }}
              />
            </div>
            <div className="theme-row theme-blink" style={{ color: blockedColor }}>
              Open Ports Required for Crack: 128
            </div>
            <div
              className="theme-inviolable theme-blink-soft"
              style={{
                background: traceBar,
                borderColor: brightLocked,
                color: "#fff",
              }}
            >
              INVIOLABILITY ERROR
            </div>
            <div className="theme-row" style={{ gap: 8 }}>
              <span style={{ color: brightUnlocked }}>Successful</span>
              <span style={{ color: subtle }}>·</span>
              <span style={{ color: brightLocked }}>Failed</span>
            </div>
            <div className="theme-progress" style={{ background: unlocked, height: 8 }}>
              <div
                className="theme-progress-fill"
                style={{ width: "100%", background: brightUnlocked }}
              />
            </div>
          </div>
        </div>
        <div className="dim" style={{ color: subtle, fontSize: 10 }}>
          进度条 lockedColor → brightLockedColor · 成功 brightUnlockedColor · 警告 warningColor
        </div>
      </>
    );
  }

  // denied
  return (
    <>
      <div className="theme-login-panel" style={{ background: locked }}>
        <div style={{ color: white }}>
          Login <span style={{ color: brightLocked }}>Failed</span>
        </div>
        <div className="theme-login-field" style={{ borderBottomColor: subtle }}>
          <span style={{ color: white }}>username :</span>
          <span style={{ color: white }}>admin</span>
        </div>
        <div className="theme-login-field" style={{ borderBottomColor: subtle }}>
          <span style={{ color: white }}>password :</span>
          <span style={{ color: white }}>********</span>
        </div>
        <div className="theme-row" style={{ gap: 6, marginTop: 4 }}>
          <span
            className="theme-btn"
            style={{ background: a.colorCss("indentBackgroundColor"), color: white }}
          >
            Back
          </span>
          <span
            className="theme-btn"
            style={{ background: a.colorCss("indentBackgroundColor"), color: white }}
          >
            Retry
          </span>
        </div>
      </div>
      <div style={{ color: brightUnlocked }}>Login Successful</div>
      <div style={{ color: brightLocked }}>Connection Denied by Remote Server</div>
      <div
        className="theme-disconnected"
        style={{
          background: a.colorCss("indentBackgroundColor"),
          color: subtle,
        }}
      >
        Disconnected
      </div>
    </>
  );
}
