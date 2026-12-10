import { createRoot } from "react-dom/client";
import { createVmuxClient } from "@vmux/sdk";
import { VmuxProvider } from "@vmux/sdk/react";
import { App } from "./App";

const client = createVmuxClient();

createRoot(document.getElementById("root")!).render(
  <VmuxProvider client={client}>
    <App />
  </VmuxProvider>,
);
