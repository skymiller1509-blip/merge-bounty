import { test } from "node:test";
import assert from "node:assert/strict";
import { Keypair, StrKey, scValToNative } from "@stellar/stellar-sdk";
import { formatAmount, parseClosingIssues, parsePayouts, PayoutError } from "../src/parse.ts";
import { renderComment } from "../src/report.ts";
import { payoutsToScVal } from "../src/stellar.ts";

const REPO = "acme/widgets";
const A = Keypair.random().publicKey();
const B = Keypair.random().publicKey();
const C = Keypair.random().publicKey();

test("closing keywords in many shapes", () => {
  const body = `Fixes #12
closes acme/widgets#7, Resolves https://github.com/acme/widgets/issues/30
resolved: #12 (duplicate)
FIXED #5`;
  assert.deepEqual(parseClosingIssues(body, REPO), [5, 7, 12, 30]);
});

test("ignores other repos, plain mentions, code and comments", () => {
  const body = `See #3 and relates to #4.
Fixes other/repo#9
\`\`\`
Fixes #100
\`\`\`
<!-- closes #101 -->
prefix#2 fixes#8`;
  assert.deepEqual(parseClosingIssues(body, REPO), []);
});

test("repo match is case-insensitive", () => {
  assert.deepEqual(parseClosingIssues("Closes Acme/Widgets#4", "ACME/widgets"), [4]);
});

test("empty body", () => {
  assert.deepEqual(parseClosingIssues(null, REPO), []);
  assert.deepEqual(parsePayouts(undefined), []);
  assert.deepEqual(parsePayouts("no bounty here"), []);
});

test("single recipient gets 100%", () => {
  assert.deepEqual(parsePayouts(`Fixes #1\n\nbounty: ${A}\n`), [{ to: A, bps: 10_000 }]);
});

test("accepts list bullets, Bounty-Address and lowercase input", () => {
  assert.deepEqual(parsePayouts(`- Bounty-Address: ${A.toLowerCase()}`), [{ to: A, bps: 10_000 }]);
});

test("equal split puts rounding on the last recipient", () => {
  const p = parsePayouts(`bounty: ${A}\nbounty: ${B}\nbounty: ${C}`);
  assert.deepEqual(p.map((x) => x.bps), [3333, 3333, 3334]);
});

test("explicit percentages incl. decimals", () => {
  const p = parsePayouts(`bounty: ${A} 70%\nbounty: ${B} 29.5%\nbounty: ${C} 0.5%`);
  assert.deepEqual(p.map((x) => x.bps), [7000, 2950, 50]);
});

test("rejects bad splits", () => {
  assert.throws(() => parsePayouts(`bounty: ${A} 70%\nbounty: ${B} 20%`), PayoutError);
  assert.throws(() => parsePayouts(`bounty: ${A} 70%\nbounty: ${B}`), PayoutError);
  assert.throws(() => parsePayouts(`bounty: ${A} 0%\nbounty: ${B} 100%`), PayoutError);
  assert.throws(() => parsePayouts(`bounty: ${A}\nbounty: ${A}`), PayoutError);
});

test("rejects invalid checksums", () => {
  const bad = A.slice(0, 55) + (A.endsWith("A") ? "B" : "A");
  assert.throws(() => parsePayouts(`bounty: ${bad}`), PayoutError);
});

test("accepts contract (C...) recipients", () => {
  const contract = StrKey.encodeContract(Buffer.alloc(32, 7));
  assert.deepEqual(parsePayouts(`bounty: ${contract}`), [{ to: contract, bps: 10_000 }]);
});

test("too many recipients", () => {
  const lines = Array.from({ length: 11 }, () => `bounty: ${Keypair.random().publicKey()}`).join("\n");
  assert.throws(() => parsePayouts(lines), /at most 10/);
});

test("payouts encode as sorted-key maps", () => {
  const v = payoutsToScVal([{ to: A, bps: 10_000 }]);
  assert.deepEqual(scValToNative(v), [{ bps: 10_000, to: A }]);
  // Soroban requires map keys in sorted order.
  const shape = JSON.parse(JSON.stringify(v)) as { vec: { map: { key: { symbol: string } }[] }[] };
  assert.deepEqual(shape.vec[0].map.map((e) => e.key.symbol), ["bps", "to"]);
});

test("formatAmount", () => {
  assert.equal(formatAmount(1_000_000_000n), "100");
  assert.equal(formatAmount(12_345_000n), "1.2345");
  assert.equal(formatAmount(1n), "0.0000001");
});

test("comment lists outcomes and links tx", () => {
  const md = renderComment(
    [
      { issue: 4, bountyId: "1", status: "released", detail: "100 paid to GABC…WXYZ (100%)", hash: "abc" },
      { issue: 5, status: "skipped", detail: "no bounty on this issue" },
    ],
    "https://stellar.expert/explorer/testnet/tx/",
  );
  assert.match(md, /✅ #4 \(bounty 1\)/);
  assert.match(md, /\[tx\]\(https:\/\/stellar.expert\/explorer\/testnet\/tx\/abc\)/);
  assert.doesNotMatch(md, /To get paid/);
  const failed = renderComment([{ issue: 4, bountyId: "1", status: "failed", detail: "no line" }], "x/");
  assert.match(failed, /To get paid/);
});
