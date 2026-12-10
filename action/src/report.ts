// What the Action reports back on the PR.

export interface Outcome {
  issue: number;
  bountyId?: string;
  status: "released" | "pending" | "skipped" | "failed";
  detail: string;
  hash?: string;
}

const ICONS: Record<Outcome["status"], string> = {
  released: "✅",
  pending: "⏳",
  skipped: "➖",
  failed: "⚠️",
};

export function renderComment(outcomes: Outcome[], explorerTxUrl: string): string {
  const rows = outcomes.map((o) => {
    const tx = o.hash ? ` · [tx](${explorerTxUrl}${o.hash})` : "";
    return `- ${ICONS[o.status]} #${o.issue} (bounty ${o.bountyId ?? "-"}): ${o.detail}${tx}`;
  });
  const hint = outcomes.some((o) => o.status === "failed")
    ? [
        "",
        "To get paid, add a line like `bounty: G...YOURADDRESS` to the PR description, then ask a maintainer to re-run the **Merge Bounty** workflow for this PR.",
      ]
    : [];
  return ["### Merge Bounty", ...rows, ...hint, "", "<sub>Escrow on Stellar · released by this repo's releaser key on merge</sub>"].join("\n");
}

export function short(a: string): string {
  return `${a.slice(0, 4)}…${a.slice(-4)}`;
}
