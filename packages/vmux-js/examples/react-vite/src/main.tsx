import { createRoot } from "react-dom/client";
import { createVmuxClient } from "@vmux/sdk";
import { VmuxProvider } from "@vmux/sdk/react";
import { App } from "./App";

const env = (import.meta as { env?: Record<string, string | undefined> }).env;
const token =
  new URLSearchParams(window.location.search).get("token") ??
  env?.VITE_VMUX_TOKEN;
const client = createVmuxClient({ token, waitMs: 15000 });

createRoot(document.getElementById("root")!).render(
  <VmuxProvider client={client}>
    <App />
  </VmuxProvider>,
);
