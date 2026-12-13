import { runBot } from "@program-the-flag/node-sdk";
const strategy = process.argv.includes("--build-your-bot")
  ? await import("./controller-build-your-bot.mjs")
  : await import("./controller.mjs");

if (typeof strategy.inputs !== "function") throw new Error("The controller must export inputs()");
if (!process.argv.includes("--check")) await runBot(strategy, process.env);
