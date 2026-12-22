// Runs a web export in Chromium and prints what the game printed: node web_test.js <folder with index.html>
const http = require("http"), fs = require("fs"), path = require("path");
const { chromium } = require("playwright");

const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
const server = http.createServer((request, response) => {
  const file = path.join(process.argv[2], request.url === "/" ? "index.html" : request.url.split("?")[0]);
  if (!fs.existsSync(file)) return response.writeHead(404).end();
  response.writeHead(200, { "Content-Type": types[path.extname(file)] || "application/octet-stream" });
  fs.createReadStream(file).pipe(response);
});

server.listen(0, async () => {
  const browser = await chromium.launch({ args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
  const page = await browser.newPage();
  const finished = new Promise((resolve) => {
    page.on("console", (message) => {
      console.log(message.text());
      if (message.text().includes("EMBER done")) setTimeout(resolve, 300);
    });
    setTimeout(resolve, 60000);
  });
  page.on("pageerror", (error) => console.log("page error:", error.message));
  await page.goto(`http://localhost:${server.address().port}/`);
  await finished;
  await browser.close();
  server.close();
});
