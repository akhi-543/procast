// Runs one extension command. Redirects @raycast/api and react to procast's copies.
const Module = require("node:module");
const path = require("node:path");
const { parentPort, workerData } = require("node:worker_threads");

const ours = {
  "@raycast/api": path.join(__dirname, "runtime.js"),
  react: require.resolve("react"),
  "react/jsx-runtime": require.resolve("react/jsx-runtime"),
};
const resolve = Module._resolveFilename;
Module._resolveFilename = function (request, ...rest) {
  return ours[request] ?? resolve.call(this, request, ...rest);
};

const api = require("./runtime.js");
process.on("uncaughtException", api.__fail);
process.on("unhandledRejection", api.__fail);

const load = () => {
  const mod = require(workerData.entry);
  return mod.default ?? mod;
};
const props = { arguments: workerData.arguments, launchType: workerData.launchType, launchContext: workerData.context };

// Menu-bar commands are components too; procast draws their tree as a tray menu.
if (workerData.mode === "view" || workerData.mode === "menu-bar") {
  api.__mount(load(), props);
} else {
  // no-view (and background interval) commands are plain async functions. The runtime's message
  // listener keeps this thread alive, so a finished command has to end it, or every interval
  // run leaks a worker. setImmediate: storage writes queued by the command go first.
  const finish = (error) =>
    setImmediate(() => {
      parentPort.postMessage({ t: "exit", error });
      process.exit();
    });
  Promise.resolve()
    .then(() => load()(props))
    .then(
      () => finish(),
      (e) => finish(String(e?.stack ?? e)),
    );
}
