import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "rc-dock/dist/rc-dock.css";
import "./styles.css";
import "./dock.css";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
