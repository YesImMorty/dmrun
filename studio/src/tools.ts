import { el, host } from "./tools-host";
import css from "./tools.css";
import { demoTransport } from "./demo";
import { access } from "./views/access";
import { atelier } from "./views/atelier";
import { developer } from "./views/developer";
import { liveOps } from "./views/live-ops";
import { roundControls } from "./views/rounds";
import { configuration } from "./views/settings";

// Load canvas controls and map pins only with the optional workbench.
document.head.append(el("style", "", css));
host.tools = { access, atelier, configuration, developer, liveOps, roundControls, demoTransport };
