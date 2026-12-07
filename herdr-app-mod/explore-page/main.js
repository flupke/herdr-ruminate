import { appHome, focused } from "herdr";
import { REVIEWER, fail, keyMod, machineOf, reviewTerminals, reviewerOn, run } from "./common.js";

const OPEN_PAGE = `${appHome()}/mods/herdr-progressive-reviewer-page/open-page.sh`;

const NO_PAGE = 3;

const OPEN_TIMEOUT_MS = 20000;

async function openPage() {
  const at = focused();
  if (!at?.tab) return;
  const review = reviewTerminals(at.tab)[0];
  if (!review) return fail("Open one with its key first.", "No review pane in this tab");
  const machine = machineOf(review.address);
  const place = [review.labels["herdr.space"], review.labels["herdr.tab"]];
  const reviewer = machine ? await reviewerOn(machine) : REVIEWER ?? review.argv[0];
  if (!reviewer) return;
  const url = await pageAddress(controlOf(reviewer), place, machine);
  if (!url) return;
  const result = await run("bash", [OPEN_PAGE, url], { timeout: OPEN_TIMEOUT_MS });
  if (result.code !== 0) fail(result.stderr.trim() || `exit ${result.code}`, "Cannot open the Explore page");
}

function controlOf(reviewer) {
  return `${reviewer.slice(0, reviewer.lastIndexOf("/"))}/reviewer-control`;
}

async function pageAddress(control, place, machine) {
  const result = await run(control, ["explore-page-address", ...place], { machine });
  const url = result.stdout.trim();
  if (result.code === 0 && url) return url;
  const where = machine ? ` on ${machine}` : "";
  const why = result.stderr.trim() || `exit ${result.code}`;
  if (result.code === NO_PAGE) fail("Wait for the review pane to start and connect to Tailscale.", `No Explore page${where}`);
  else if (why.includes("usage:")) fail("Run make install, which installs there too.", `Update the reviewer${where}`);
  else fail(why, `Cannot find the Explore page${where}`);
  return null;
}

export default keyMod(openPage);
