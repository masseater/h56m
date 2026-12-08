import type { H56mConfig } from "#/config/index.ts";

declare module "vite" {
  /** Adds the secret scanner settings to the Vite config so they can live in vite.config.ts. */
  interface UserConfig {
    readonly h56m?: H56mConfig;
  }
}

export type { H56mConfig } from "#/config/index.ts";
