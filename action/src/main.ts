// Merge Bounty GitHub Action.
//
// Runs on `pull_request_target: closed`. When the PR was merged and its body
// closes an issue that has an open bounty, it calls `release` on the escrow
// contract, signed with the repository's releaser key, and comments the
// transaction hash on the PR.
//
// The same file runs locally for the demo: set GITHUB_EVENT_PATH to a PR
// event JSON, GITHUB_REPOSITORY, and the INPUT_* variables (see action.yml).
import { readFileSync } from "node:fs";
import * as core from "@actions/core";
import { Keypair } from "@stellar/stellar-sdk";
import { PayoutError, formatAmount, parseClosingIssues, parsePayouts, type Payout } from "./parse.ts";
import { renderComment, short, type Outcome } from "./report.ts";
import { MergeBountyClient, NETWORKS, type Network } from "./stellar.ts";

interface PullRequestEvent {
  action?: string;
  pull_request?: {
    number: number;
    merged?: boolean;
    body?: string | null;
    html_url?: string;
    user?: { login?: string };
    labels?: { name: string }[];
  };
  repository?: { full_name?: string };
}

const SKIP_LABEL = "bounty:skip";

async function run(): Promise<void> {
  const contractId = core.getInput("contract_id", { required: true });
  const secret = core.getInput("releaser_secret", { required: true });
  const network = (core.getInput("network") || "testnet") as Network;
  if (!(network in NETWORKS)) throw new Error(`network must be testnet or mainnet, got ${network}`);
  const rpcUrl = core.getInput("rpc_url") || NETWORKS[network].rpcUrl;
  const token = core.getInput("github_token");
  const explorer = core.getInput("explorer_url") || `https://stellar.expert/explorer/${network === "mainnet" ? "public" : "testnet"}/tx/`;
  core.setSecret(secret);

  const event = JSON.parse(readFileSync(process.env.GITHUB_EVENT_PATH ?? "", "utf8")) as PullRequestEvent;
  const repo = (process.env.GITHUB_REPOSITORY ?? event.repository?.full_name ?? "").toLowerCase();
  if (!repo.includes("/")) throw new Error("GITHUB_REPOSITORY is not set");

  // Manual re-run (workflow_dispatch with pr_number): read the PR as it is now,
  // e.g. after the contributor added their bounty line to the description.
  let pr = event.pull_request;
  let merged = event.action === "closed" && pr?.merged === true;
  const manualPr = core.getInput("pr_number");
  if (!pr && manualPr) {
    if (!token) throw new Error("github_token is required with pr_number");
    const res = await gh(token, `/repos/${repo}/pulls/${Number(manualPr)}`);
    if (!res.ok) throw new Error(`could not read PR #${manualPr}: HTTP ${res.status}`);
    pr = (await res.json()) as NonNullable<PullRequestEvent["pull_request"]>;
    merged = pr.merged === true;
  }
  if (!pr) return core.info("Not a pull_request event and no pr_number given; nothing to do.");
  if (!merged) return core.info(`PR #${pr.number} was not merged; nothing to do.`);
  if (pr.labels?.some((l) => l.name.toLowerCase() === SKIP_LABEL)) {
    return core.info(`PR #${pr.number} has the ${SKIP_LABEL} label; skipping.`);
  }

  const issues = new Set(parseClosingIssues(pr.body, repo));
  if (token) for (const n of await closingIssuesFromGraphQL(token, repo, pr.number)) issues.add(n);
  if (issues.size === 0) return core.info(`PR #${pr.number} does not close any issue in ${repo}.`);

  let payouts: Payout[] = [];
  let payoutProblem = "";
  try {
    payouts = parsePayouts(pr.body);
    if (payouts.length === 0) payoutProblem = "no `bounty: G...` line in the PR description";
  } catch (e) {
    payoutProblem = e instanceof PayoutError ? e.message : String(e);
  }

  const client = new MergeBountyClient(contractId, NETWORKS[network].passphrase, rpcUrl);
  const signer = Keypair.fromSecret(secret);
  const outcomes: Outcome[] = [];

  for (const issue of [...issues].sort((a, b) => a - b)) {
    const id = await client.bountyForIssue(repo, issue);
    if (id === undefined) {
      outcomes.push({ issue, status: "skipped", detail: "no bounty on this issue" });
      continue;
    }
    const bounty = await client.getBounty(id);
    if (!bounty || bounty.status !== "Open") {
      outcomes.push({ issue, bountyId: String(id), status: "skipped", detail: `bounty is ${bounty?.status ?? "missing"}` });
      continue;
    }
    if (payoutProblem) {
      outcomes.push({ issue, bountyId: String(id), status: "failed", detail: payoutProblem });
      continue;
    }
    try {
      const res = await client.release(signer, id, pr.number, payouts);
      const after = await client.getBounty(id);
      const pending = after?.status === "PendingRelease";
      outcomes.push({
        issue,
        bountyId: String(id),
        status: pending ? "pending" : "released",
        detail: `${formatAmount(bounty.total)} ${pending ? "queued (challenge window)" : "paid"} to ${payouts.map((p) => `${short(p.to)} (${p.bps / 100}%)`).join(", ")}`,
        hash: res.hash,
      });
    } catch (e) {
      outcomes.push({ issue, bountyId: String(id), status: "failed", detail: e instanceof Error ? e.message : String(e) });
    }
  }

  for (const o of outcomes) core.info(`#${o.issue}: ${o.status} ${o.detail}${o.hash ? ` tx ${o.hash}` : ""}`);
  const hashes = outcomes.flatMap((o) => (o.hash ? [o.hash] : []));
  core.setOutput("tx_hashes", hashes.join(","));
  core.setOutput("result", JSON.stringify(outcomes));

  const relevant = outcomes.filter((o) => o.status !== "skipped" || o.bountyId);
  if (token && relevant.length > 0 && core.getInput("comment") !== "false") {
    await comment(token, repo, pr.number, renderComment(relevant, explorer));
  }
  if (outcomes.some((o) => o.status === "failed")) core.setFailed("one or more bounty releases failed; see the log");
}

async function gh(token: string, path: string, init: RequestInit = {}): Promise<Response> {
  const api = process.env.GITHUB_API_URL ?? "https://api.github.com";
  return fetch(`${api}${path}`, {
    ...init,
    headers: {
      authorization: `Bearer ${token}`,
      accept: "application/vnd.github+json",
      "content-type": "application/json",
      "user-agent": "merge-bounty-action",
    },
  });
}

/** Issues GitHub itself links as "closed by this PR" (includes sidebar links). */
async function closingIssuesFromGraphQL(token: string, repo: string, pr: number): Promise<number[]> {
  const [owner, name] = repo.split("/");
  const query = `query($o:String!,$n:String!,$p:Int!){repository(owner:$o,name:$n){pullRequest(number:$p){closingIssuesReferences(first:20){nodes{number repository{nameWithOwner}}}}}}`;
  try {
    const res = await gh(token, "/graphql", { method: "POST", body: JSON.stringify({ query, variables: { o: owner, n: name, p: pr } }) });
    if (!res.ok) return [];
    const json = (await res.json()) as {
      data?: { repository?: { pullRequest?: { closingIssuesReferences?: { nodes?: { number: number; repository: { nameWithOwner: string } }[] } } } };
    };
    return (json.data?.repository?.pullRequest?.closingIssuesReferences?.nodes ?? [])
      .filter((n) => n.repository.nameWithOwner.toLowerCase() === repo)
      .map((n) => n.number);
  } catch {
    return [];
  }
}

async function comment(token: string, repo: string, pr: number, body: string): Promise<void> {
  const res = await gh(token, `/repos/${repo}/issues/${pr}/comments`, { method: "POST", body: JSON.stringify({ body }) });
  if (!res.ok) core.warning(`could not comment on PR #${pr}: HTTP ${res.status}`);
}

run().catch((e: unknown) => core.setFailed(e instanceof Error ? e.message : String(e)));
