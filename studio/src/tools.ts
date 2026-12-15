import { el, host } from "./tools-host";
import css from "./tools.css";
import { atelier } from "./views/atelier";
import { developer } from "./views/developer";
import { roundControls } from "./views/rounds";

// Load canvas controls and map pins only with the optional workbench.
document.head.append(el("style", "", css));
host.tools = { atelier, developer, roundControls };
