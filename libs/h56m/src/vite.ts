import type { H56mConfig } from "#/config/index.ts";

declare module "vite" {
  interface UserConfig {
    readonly h56m?: H56mConfig;
  }
}

export type { H56mConfig } from "#/config/index.ts";
