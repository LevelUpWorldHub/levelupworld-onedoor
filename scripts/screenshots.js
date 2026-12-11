const { chromium } = require("playwright-core");
const OUT = "/workspace/relate-hackathon/preview";
(async () => {
  const b = await chromium.launch({ executablePath: "/usr/bin/google-chrome", args: ["--no-sandbox"] });
  const p = await b.newPage({ viewport: { width: 1360, height: 900 }, deviceScaleFactor: 1 });
  await p.goto("https://levelupworld-onedoor.vercel.app/", { waitUntil: "networkidle" });
  await p.waitForTimeout(1500);
  await p.screenshot({ path: `${OUT}/01-home.png` });
  await p.click("button[type=submit]");
  await p.waitForTimeout(2500);
  await p.screenshot({ path: `${OUT}/02-results-first-door.png`, fullPage: false });
  const g = await p.$("#graph"); if (g) { await g.scrollIntoViewIfNeeded(); await p.waitForTimeout(800); await g.screenshot({ path: `${OUT}/03-graph-paths.png` }); }
  const t = await p.$("#trust"); if (t) { const card = await t.evaluateHandle((e) => e.closest("section")); await card.asElement().scrollIntoViewIfNeeded(); await card.asElement().screenshot({ path: `${OUT}/04-trust-panel.png` }); }
  await p.screenshot({ path: `${OUT}/05-full-page.png`, fullPage: true });
  await b.close();
})().catch((e) => { console.error(e); process.exit(1); });
