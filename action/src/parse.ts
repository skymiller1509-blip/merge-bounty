// Pure parsing helpers: no network, no GitHub, so they are easy to unit test.
import { StrKey } from "@stellar/stellar-sdk";

export const BPS_TOTAL = 10_000;
export const MAX_RECIPIENTS = 10;

export interface Payout {
  /** Stellar account (G...) or contract (C...) address. */
  to: string;
  /** Share in basis points; all payouts sum to 10 000. */
  bps: number;
}

const KEYWORDS = "close|closes|closed|fix|fixes|fixed|resolve|resolves|resolved";

/**
 * Issue numbers a PR body closes in `repo` ("owner/name"), using GitHub's
 * closing keywords: `Fixes #12`, `closes owner/name#12`,
 * `Resolves https://github.com/owner/name/issues/12`.
 * References to other repositories are ignored.
 */
export function parseClosingIssues(body: string | null | undefined, repo: string): number[] {
  if (!body) return [];
  const want = repo.toLowerCase();
  const found = new Set<number>();
  const re = new RegExp(
    String.raw`\b(?:${KEYWORDS})\b:?\s+` +
      String.raw`(?:(?:https?://github\.com/)?([\w.-]+/[\w.-]+)(?:#|/issues/)|#)(\d+)\b`,
    "gi",
  );
  for (const m of stripCode(body).matchAll(re)) {
    const ref = m[1]?.toLowerCase();
    if (ref && ref !== want) continue;
    const n = Number(m[2]);
    if (Number.isSafeInteger(n) && n > 0) found.add(n);
  }
  return [...found].sort((a, b) => a - b);
}

/**
 * Payout lines in a PR body. One line per recipient:
 *
 *     bounty: GABC...XYZ
 *     bounty: GABC...XYZ 70%
 *     bounty: GDEF...UVW 30%
 *
 * With no percentages the bounty is split equally. With percentages they
 * must be given for every line and add up to 100. Shares may use up to two
 * decimals (basis points). Rounding dust goes to the last recipient on-chain.
 */
export function parsePayouts(body: string | null | undefined): Payout[] {
  if (!body) return [];
  const lines = stripCode(body)
    .split(/\r?\n/)
    .map((l) => l.trim())
    .map((l) => /^(?:[-*]\s*)?bounty(?:[-\s]address)?\s*:\s*([A-Z0-9]{56})(?:\s+(\d{1,3}(?:\.\d{1,2})?)\s*%)?\s*$/i.exec(l))
    .filter((m): m is RegExpExecArray => m !== null);
  if (lines.length === 0) return [];
  if (lines.length > MAX_RECIPIENTS) {
    throw new PayoutError(`at most ${MAX_RECIPIENTS} bounty recipients are supported`);
  }

  const seen = new Set<string>();
  const entries = lines.map((m) => {
    const to = m[1].toUpperCase();
    if (!StrKey.isValidEd25519PublicKey(to) && !StrKey.isValidContract(to)) {
      throw new PayoutError(`not a valid Stellar address: ${to}`);
    }
    if (seen.has(to)) throw new PayoutError(`duplicate bounty recipient: ${to}`);
    seen.add(to);
    return { to, pct: m[2] };
  });

  const withPct = entries.filter((e) => e.pct !== undefined).length;
  if (withPct === 0) {
    const base = Math.floor(BPS_TOTAL / entries.length);
    return entries.map((e, i) => ({
      to: e.to,
      bps: i === entries.length - 1 ? BPS_TOTAL - base * (entries.length - 1) : base,
    }));
  }
  if (withPct !== entries.length) {
    throw new PayoutError("give a percentage on every bounty line, or on none");
  }
  const payouts = entries.map((e) => ({ to: e.to, bps: Math.round(Number(e.pct) * 100) }));
  if (payouts.some((p) => p.bps <= 0)) throw new PayoutError("every share must be above 0%");
  const sum = payouts.reduce((a, p) => a + p.bps, 0);
  if (sum !== BPS_TOTAL) {
    throw new PayoutError(`bounty shares add up to ${sum / 100}%, not 100%`);
  }
  return payouts;
}

export class PayoutError extends Error {}

/** Drop fenced code blocks and HTML comments so templates and examples don't count. */
function stripCode(body: string): string {
  return body.replace(/```[\s\S]*?```/g, "").replace(/<!--[\s\S]*?-->/g, "");
}

/** Format an i128 token amount with `decimals` decimals ("12.5"). */
export function formatAmount(raw: bigint, decimals = 7): string {
  const neg = raw < 0n;
  const v = neg ? -raw : raw;
  const base = 10n ** BigInt(decimals);
  const whole = v / base;
  const frac = (v % base).toString().padStart(decimals, "0").replace(/0+$/, "");
  return `${neg ? "-" : ""}${whole}${frac ? "." + frac : ""}`;
}
