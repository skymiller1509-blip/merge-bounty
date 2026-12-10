import { StellarWalletsKit } from "@creit.tech/stellar-wallets-kit/sdk";
import { defaultModules } from "@creit.tech/stellar-wallets-kit/modules/utils";
import { Networks } from "@creit.tech/stellar-wallets-kit/types";
import { StrKey } from "@stellar/stellar-sdk";
import { Chain, addr, fromUnits, i128, str, toUnits, u64, type Bounty, type Deployment } from "./chain";

const $ = <T extends HTMLElement>(sel: string) => document.querySelector<T>(sel)!;

let chain: Chain;
let address: string | undefined;
let meta = { symbol: "XLM", decimals: 7 };
const verified = new Map<string, Promise<boolean>>();

function banner(msg: string, kind: "info" | "ok" | "error" = "info") {
  const b = $("#banner");
  b.hidden = false;
  b.className = `banner ${kind}`;
  b.innerHTML = msg;
}

function esc(s: string): string {
  return s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
}

function explorerTx(hash: string): string {
  return `<a href="https://stellar.expert/explorer/${chain.d.network === "mainnet" ? "public" : "testnet"}/tx/${hash}" target="_blank" rel="noopener">${hash.slice(0, 10)}…</a>`;
}

async function sign(txXdr: string): Promise<string> {
  const { signedTxXdr } = await StellarWalletsKit.signTransaction(txXdr, {
    networkPassphrase: chain.d.networkPassphrase,
    address,
  });
  return signedTxXdr;
}

async function requireWallet(): Promise<string> {
  if (!address) await connect();
  if (!address) throw new Error("connect a wallet first");
  return address;
}

async function connect() {
  const res = await StellarWalletsKit.authModal();
  address = res.address;
  $("#connect").textContent = `${address.slice(0, 4)}…${address.slice(-4)}`;
}

/**
 * Anti-squatting check: the repo itself must publish the contract and the
 * maintainer address in .github/merge-bounty.json on its default branch.
 */
function isVerified(repo: string): Promise<boolean> {
  if (!verified.has(repo)) {
    verified.set(
      repo,
      (async () => {
        try {
          const [file, onchain] = await Promise.all([
            fetch(`https://raw.githubusercontent.com/${repo}/HEAD/.github/merge-bounty.json`).then((r) => (r.ok ? r.json() : null)),
            chain.getRepo(repo),
          ]);
          return !!file && !!onchain && file.contract === chain.d.contractId && file.owner === onchain.owner;
        } catch {
          return false;
        }
      })(),
    );
  }
  return verified.get(repo)!;
}

function statusCell(b: Bounty, nowSecs: bigint): string {
  if (b.status === "Open" && nowSecs >= b.expires_at) return `<span class="st expired">Expired</span>`;
  return `<span class="st ${b.status.toLowerCase()}">${b.status === "PendingRelease" ? "Pending release" : b.status}</span>`;
}

function actionCell(b: Bounty, nowSecs: bigint): string {
  const id = String(b.id);
  if (b.status === "Open" && nowSecs >= b.expires_at) return `<button data-act="refund" data-id="${id}">Refund funders</button>`;
  if (b.status === "Open") return `<button class="ghost" data-act="topup" data-id="${id}">Top up</button>`;
  if (b.status === "PendingRelease") return `<button data-act="finalize" data-id="${id}">Finalize</button>`;
  return "";
}

async function loadBounties() {
  const body = $("#bounties");
  try {
    const n = await chain.count();
    if (n === 0) {
      body.innerHTML = `<tr><td colspan="7">No bounties yet.</td></tr>`;
      return;
    }
    const ids = Array.from({ length: Math.min(n, 50) }, (_, i) => n - i);
    const list = (await Promise.all(ids.map((id) => chain.getBounty(id)))).filter((b): b is Bounty => !!b);
    const now = BigInt(Math.floor(Date.now() / 1000));
    body.innerHTML = list
      .map((b) => {
        const repo = esc(b.repo);
        return `<tr>
          <td>${b.id}</td>
          <td><a href="https://github.com/${repo}/issues/${b.issue}" target="_blank" rel="noopener">${repo}#${b.issue}</a>
              <span class="badge" data-verify="${repo}">…</span></td>
          <td>${fromUnits(b.total, meta.decimals)} ${esc(meta.symbol)}</td>
          <td>${b.funders.length}</td>
          <td>${new Date(Number(b.expires_at) * 1000).toLocaleDateString()}</td>
          <td>${statusCell(b, now)}</td>
          <td>${actionCell(b, now)}</td>
        </tr>`;
      })
      .join("");
    for (const el of body.querySelectorAll<HTMLElement>("[data-verify]")) {
      isVerified(el.dataset.verify!).then((ok) => {
        el.textContent = ok ? "verified" : "unverified";
        el.className = `badge ${ok ? "ok" : "warn"}`;
        el.title = ok
          ? "The repository publishes this contract and maintainer in .github/merge-bounty.json"
          : "The repository has not confirmed this registration. Fund with care.";
      });
    }
  } catch (e) {
    body.innerHTML = `<tr><td colspan="7">Could not load bounties: ${esc(String(e))}</td></tr>`;
  }
}

async function run(label: string, fn: () => Promise<string>) {
  try {
    banner(`${label}… confirm in your wallet.`);
    const hash = await fn();
    banner(`${label} done · ${explorerTx(hash)}`, "ok");
    await loadBounties();
  } catch (e) {
    banner(`${label} failed: ${esc(e instanceof Error ? e.message : String(e))}`, "error");
  }
}

async function onFund(ev: SubmitEvent) {
  ev.preventDefault();
  const f = new FormData(ev.target as HTMLFormElement);
  const repo = String(f.get("repo")).trim().toLowerCase();
  const issue = Number(f.get("issue"));
  const amount = toUnits(String(f.get("amount")), meta.decimals);
  const days = Number(f.get("days"));
  await run("Funding", async () => {
    const me = await requireWallet();
    if (!(await chain.getRepo(repo))) throw new Error(`${repo} is not registered yet; ask its maintainer to register it`);
    const existing = await chain.bountyForIssue(repo, issue);
    const open = existing !== undefined && (await chain.getBounty(Number(existing)))?.status === "Open";
    if (open) return chain.invoke(me, sign, "top_up", addr(me), u64(existing!), i128(amount));
    const expires = BigInt(Math.floor(Date.now() / 1000) + days * 86_400);
    return chain.invoke(me, sign, "create_bounty", addr(me), str(repo), u64(issue), addr(chain.d.tokenId), i128(amount), u64(expires));
  });
}

async function onRegister(ev: SubmitEvent) {
  ev.preventDefault();
  const f = new FormData(ev.target as HTMLFormElement);
  const repo = String(f.get("repo")).trim().toLowerCase();
  const releaser = String(f.get("releaser")).trim();
  const secs = Math.round(Number(f.get("hours")) * 3600);
  await run("Registering", async () => {
    if (!StrKey.isValidEd25519PublicKey(releaser)) throw new Error("releaser must be a G… address");
    const me = await requireWallet();
    return chain.invoke(me, sign, "register_repo", addr(me), str(repo), addr(releaser), u64(secs));
  });
}

async function onTableClick(ev: MouseEvent) {
  const btn = (ev.target as HTMLElement).closest<HTMLButtonElement>("button[data-act]");
  if (!btn) return;
  const id = BigInt(btn.dataset.id!);
  const act = btn.dataset.act;
  if (act === "topup") {
    const v = prompt(`Top up bounty ${id} by how many ${meta.symbol}?`);
    if (!v) return;
    const amount = toUnits(v, meta.decimals);
    await run("Top-up", async () => {
      const me = await requireWallet();
      return chain.invoke(me, sign, "top_up", addr(me), u64(id), i128(amount));
    });
  } else if (act === "refund") {
    await run("Refund", async () => chain.invoke(await requireWallet(), sign, "refund_expired", u64(id)));
  } else if (act === "finalize") {
    await run("Finalize", async () => chain.invoke(await requireWallet(), sign, "finalize", u64(id)));
  }
}

async function main() {
  const d = (await fetch("/deployment.json").then((r) => r.json())) as Deployment;
  if (!d.contractId) {
    banner("No contract configured. Run <code>./scripts/demo.sh</code> (or <code>scripts/deploy.sh</code>) to deploy to testnet; it writes <code>web/public/deployment.json</code>.", "error");
    $("#bounties").innerHTML = `<tr><td colspan="7">—</td></tr>`;
    return;
  }
  chain = new Chain(d);
  $("#network").textContent = d.network;
  $("#contract-link").innerHTML = `Contract <a href="https://stellar.expert/explorer/${d.network === "mainnet" ? "public" : "testnet"}/contract/${d.contractId}" target="_blank" rel="noopener">${d.contractId.slice(0, 8)}…</a>`;

  StellarWalletsKit.init({
    modules: defaultModules(),
    network: d.network === "mainnet" ? Networks.PUBLIC : Networks.TESTNET,
  });

  meta = await chain.tokenMeta(d.tokenId);
  document.querySelectorAll("[data-symbol]").forEach((el) => (el.textContent = meta.symbol));

  $("#connect").addEventListener("click", () => connect().catch((e) => banner(esc(String(e)), "error")));
  $("#refresh").addEventListener("click", () => loadBounties());
  $<HTMLFormElement>("#fund-form").addEventListener("submit", onFund);
  $<HTMLFormElement>("#repo-form").addEventListener("submit", onRegister);
  $("#bounties").addEventListener("click", onTableClick);
  await loadBounties();
}

main().catch((e) => banner(`Startup failed: ${esc(String(e))}`, "error"));
