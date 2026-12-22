// Plays a web export in Chromium and prints what the game prints.
//   node tests/web.js <folder with index.html> [seconds] [picture.png]
const http = require("http"), fs = require("fs"), path = require("path");
const { chromium } = require("playwright");

const [folder, seconds = "60", picture] = process.argv.slice(2);
const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
const server = http.createServer((request, response) => {
  const file = path.join(folder, request.url === "/" ? "index.html" : request.url.split("?")[0]);
  if (!fs.existsSync(file)) return response.writeHead(404).end();
  response.writeHead(200, { "Content-Type": types[path.extname(file)] || "application/octet-stream" });
  fs.createReadStream(file).pipe(response);
});

server.listen(0, async () => {
  const browser = await chromium.launch({ args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  const finished = new Promise((resolve) => {
    page.on("console", (message) => {
      console.log(message.text());
      if (/^passed: \d+, failed: \d+/.test(message.text())) setTimeout(resolve, 300);
    });
    setTimeout(resolve, Number(seconds) * 1000);
  });
  page.on("pageerror", (error) => console.log("page error:", error.message));
  await page.goto(`http://localhost:${server.address().port}/`);
  await finished;
  if (picture) await page.screenshot({ path: picture });
  await browser.close();
  server.close();
});
