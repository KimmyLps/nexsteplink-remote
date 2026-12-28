import "@fontsource-variable/anuphan/wght.css";
import "@fontsource-variable/jetbrains-mono/wght.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { start } from "./state/data";
import { say } from "./state/store";
import { errorText } from "./state/errors";
import { asAppError } from "./ipc/client";
import "./styles.css";
import { App } from "./ui/App";
import { ErrorBoundary } from "./ui/ErrorBoundary";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </StrictMode>,
);
start().catch((error: unknown) => say(errorText(asAppError(error))));
