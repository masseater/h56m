#!/usr/bin/env node
import { enableCompileCache, setSourceMapsSupport } from "node:module";

enableCompileCache();
setSourceMapsSupport(true, { nodeModules: true });

const { runTool } = await import("@r_masseater/vpa/run");
const { h56m } = await import("#/index.ts");

runTool(h56m());
