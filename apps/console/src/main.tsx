import "@fontsource-variable/inter";
import "./app.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app";
import { followTheme } from "./appearance";

followTheme();
createRoot(document.getElementById("root")!).render(<StrictMode><App /></StrictMode>);
