import { addMessages, el, host } from "./tools-host";
import css from "./tools.css";
import { toolsMessages } from "./tools-messages";
import { demoTransport } from "./demo";
import { access } from "./views/access";
import { atelier } from "./views/atelier";
import { configPanel } from "./views/config-files";
import { developer } from "./views/developer";
import { liveOps } from "./views/live-ops";
import { roundControls } from "./views/rounds";

// Load canvas controls and map pins only with the optional workbench.
addMessages(toolsMessages);
document.head.append(el("style", "", css));
host.tools = { access, atelier, configPanel, developer, liveOps, roundControls, demoTransport };
