const fs = require("node:fs");

const app_name = "the_first";

const browser_arg = process.argv[2];

const platform = process.platform;

const is_brave = browser_arg === "brave";
const is_chrome = browser_arg === "chrome";
const is_edge = browser_arg === "edge";
const is_firefox = browser_arg === "firefox";

const key = is_firefox ? "allowed_extensions" : "allowed_origins";

const manifest_location = platform === "win32" 
    ? `HKEY_LOCAL_MACHINE\\SOFTWARE\\\
${is_firefox ? "Mozilla" : is_edge ? "Microsoft\\Edge" : "Google\\Chrome"}\
\\NativeMessagingHosts\\${app_name}`



const manifest = {
  name: "Curious_Crow_Native_Messaging",
  description:  "Native messaging in order to communicate to the extension from the desktop app",
  type: "stdio",
  allowed_origins: [
    "a"
  ],
  path: {
    win32: "native-host.exe",
    linux: "/opt/myapp/native-host"
  }[platform]
};

if (!manifest.path) {
  throw new Error(`Unsupported platform: ${platform}`);
}

fs.writeFileSync(
  "dist/manifest.json",
  JSON.stringify(manifest, null, 2)
);

console.log("Native messaging manifest generated");