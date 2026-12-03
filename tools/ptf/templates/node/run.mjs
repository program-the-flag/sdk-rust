import { runBot } from "@program-the-flag/node-sdk";
import * as strategy from "./controller.mjs";

if (typeof strategy.inputs !== "function") throw new Error("controller.mjs must export inputs()");
if (!process.argv.includes("--check")) await runBot(strategy, process.env);
