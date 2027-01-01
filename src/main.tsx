import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./app/App";
import { Failsafe, watchForFaults } from "./app/Failsafe";
import "./styles/tokens.css";

watchForFaults();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Failsafe>
      <App />
    </Failsafe>
  </StrictMode>,
);
