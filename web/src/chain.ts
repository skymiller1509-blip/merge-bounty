// Contract reads (simulation) and wallet-signed writes for the web UI.
import {
  Account,
  Address,
  BASE_FEE,
  Contract,
  Keypair,
  TransactionBuilder,
  nativeToScVal,
  rpc,
  scValToNative,
  type xdr,
} from "@stellar/stellar-sdk";

export interface Deployment {
  network: string;
  rpcUrl: string;
  networkPassphrase: string;
  contractId: string;
  tokenId: string;
}

export type Status = "Open" | "PendingRelease" | "Released" | "Cancelled" | "Refunded";

export interface Bounty {
  id: bigint;
  repo: string;
  issue: bigint;
  token: string;
  total: bigint;
  funders: string[];
  created_at: bigint;
  expires_at: bigint;
  status: Status;
}

export interface Repo {
  owner: string;
  releaser: string;
  challenge_secs: bigint;
}

export interface Release {
  pr: bigint;
  unlock_at: bigint;
  payouts: { to: string; bps: number }[];
}

export type Signer = (txXdr: string) => Promise<string>;

export const u64 = (v: number | bigint) => nativeToScVal(BigInt(v), { type: "u64" });
export const i128 = (v: bigint) => nativeToScVal(v, { type: "i128" });
export const str = (v: string) => nativeToScVal(v, { type: "string" });
export const addr = (v: string) => new Address(v).toScVal();

/** Unit enum variants decode as ["Open"]; flatten them. */
function unwrapEnum<T>(v: unknown): T {
  return (Array.isArray(v) ? v[0] : v) as T;
}

export class Chain {
  readonly server: rpc.Server;
  readonly bounty: Contract;
  private readonly readSource = Keypair.random().publicKey();

  constructor(readonly d: Deployment) {
    this.server = new rpc.Server(d.rpcUrl, { allowHttp: d.rpcUrl.startsWith("http://") });
    this.bounty = new Contract(d.contractId);
  }

  async read(contractId: string, method: string, ...args: xdr.ScVal[]): Promise<unknown> {
    const tx = new TransactionBuilder(new Account(this.readSource, "0"), {
      fee: BASE_FEE,
      networkPassphrase: this.d.networkPassphrase,
    })
      .addOperation(new Contract(contractId).call(method, ...args))
      .setTimeout(30)
      .build();
    const sim = await this.server.simulateTransaction(tx);
    if (rpc.Api.isSimulationError(sim)) throw new Error(`${method}: ${sim.error}`);
    return sim.result?.retval ? scValToNative(sim.result.retval) : undefined;
  }

  async count(): Promise<number> {
    return Number(await this.read(this.d.contractId, "bounty_count"));
  }

  async getBounty(id: number): Promise<Bounty | undefined> {
    const raw = (await this.read(this.d.contractId, "get_bounty", u64(id))) as Bounty | undefined;
    return raw ? { ...raw, status: unwrapEnum<Status>(raw.status) } : undefined;
  }

  async getRepo(repo: string): Promise<Repo | undefined> {
    return (await this.read(this.d.contractId, "get_repo", str(repo))) as Repo | undefined;
  }

  async getRelease(id: number | bigint): Promise<Release | undefined> {
    return (await this.read(this.d.contractId, "get_release", u64(id))) as Release | undefined;
  }

  async bountyForIssue(repo: string, issue: number): Promise<bigint | undefined> {
    const v = await this.read(this.d.contractId, "bounty_for_issue", str(repo), u64(issue));
    return v === undefined || v === null ? undefined : BigInt(v as bigint);
  }

  async tokenMeta(tokenId: string): Promise<{ symbol: string; decimals: number }> {
    const [symbol, decimals] = await Promise.all([
      this.read(tokenId, "symbol").catch(() => "TOKEN"),
      this.read(tokenId, "decimals").catch(() => 7),
    ]);
    return { symbol: symbol === "native" ? "XLM" : String(symbol), decimals: Number(decimals) };
  }

  /** Build → simulate → wallet sign → submit → wait. Returns the tx hash. */
  async invoke(source: string, sign: Signer, method: string, ...args: xdr.ScVal[]): Promise<string> {
    const account = await this.server.getAccount(source);
    const tx = new TransactionBuilder(account, { fee: BASE_FEE, networkPassphrase: this.d.networkPassphrase })
      .addOperation(this.bounty.call(method, ...args))
      .setTimeout(120)
      .build();
    const prepared = await this.server.prepareTransaction(tx);
    const signed = TransactionBuilder.fromXDR(await sign(prepared.toXDR()), this.d.networkPassphrase);
    const sent = await this.server.sendTransaction(signed);
    if (sent.status === "ERROR" || sent.status === "TRY_AGAIN_LATER") throw new Error(`submit failed: ${sent.status}`);
    const res = await this.server.pollTransaction(sent.hash, { attempts: 30 });
    if (res.status !== rpc.Api.GetTransactionStatus.SUCCESS) throw new Error(`transaction ${sent.hash}: ${res.status}`);
    return sent.hash;
  }
}

/** "12.5" with 7 decimals -> 125000000n. Rejects more precision than the token has. */
export function toUnits(amount: string, decimals: number): bigint {
  const m = /^(\d+)(?:\.(\d+))?$/.exec(amount.trim());
  if (!m) throw new Error("amount must be a positive number");
  const frac = m[2] ?? "";
  if (frac.length > decimals) throw new Error(`at most ${decimals} decimals`);
  return BigInt(m[1]) * 10n ** BigInt(decimals) + BigInt(frac.padEnd(decimals, "0") || "0");
}

export function fromUnits(raw: bigint, decimals: number): string {
  const base = 10n ** BigInt(decimals);
  const frac = (raw % base).toString().padStart(decimals, "0").replace(/0+$/, "");
  return `${raw / base}${frac ? "." + frac : ""}`;
}
