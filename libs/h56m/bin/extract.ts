import { runMain } from "@r_masseater/node-main";

import { extractPresets } from "#/features/extract-presets/index.ts";

runMain("extract")(extractPresets(new URL("..", import.meta.url).pathname));
