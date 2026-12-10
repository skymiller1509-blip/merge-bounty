// Thin client for the MergeBounty contract over Stellar RPC.
import {
  Account,
  Address,
  BASE_FEE,
  Contract,
  Keypair,
  Networks,
  TransactionBuilder,
  nativeToScVal,
  rpc,
  scValToNative,
  xdr,
} from "@stellar/stellar-sdk";
import type { Payout } from "./parse.ts";

export type Network = "testnet" | "mainnet";

export const NETWORKS: Record<Network, { passphrase: string; rpcUrl: string }> = {
  testnet: { passphrase: Networks.TESTNET, rpcUrl: "https://soroban-testnet.stellar.org" },
  // No default public mainnet RPC: bring your own provider via rpc_url.
  mainnet: { passphrase: Networks.PUBLIC, rpcUrl: "" },
};

export type BountyStatus = "Open" | "PendingRelease" | "Released" | "Cancelled" | "Refunded";

export interface Bounty {
  id: bigint;
  repo: string;
  issue: bigint;
  token: string;
  total: bigint;
  funders: string[];
  created_at: bigint;
  expires_at: bigint;
  status: BountyStatus;
}

export interface ReleaseResult {
  hash: string;
  ledger?: number;
}

/** Contract enums with no payload decode as a one-element array: ["Open"]. */
function decodeBounty(raw: Record<string, unknown>): Bounty {
  const status = Array.isArray(raw.status) ? raw.status[0] : raw.status;
  return { ...(raw as unknown as Bounty), status: status as BountyStatus };
}

/** `Vec<Payout>` as the contract expects it: maps with keys sorted ("bps" < "to"). */
export function payoutsToScVal(payouts: Payout[]): xdr.ScVal {
  return xdr.ScVal.scvVec(
    payouts.map((p) =>
      xdr.ScVal.scvMap([
        new xdr.ScMapEntry({ key: xdr.ScVal.scvSymbol("bps"), val: nativeToScVal(p.bps, { type: "u32" }) }),
        new xdr.ScMapEntry({ key: xdr.ScVal.scvSymbol("to"), val: new Address(p.to).toScVal() }),
      ]),
    ),
  );
}

export class MergeBountyClient {
  readonly server: rpc.Server;
  readonly contract: Contract;

  readonly passphrase: string;

  constructor(contractId: string, passphrase: string, rpcUrl: string) {
    this.passphrase = passphrase;
    if (!rpcUrl) throw new Error("rpc_url is required for this network");
    this.server = new rpc.Server(rpcUrl, { allowHttp: rpcUrl.startsWith("http://") });
    this.contract = new Contract(contractId);
  }

  /** Read-only call: simulate and decode the return value. */
  private async view(method: string, ...args: xdr.ScVal[]): Promise<unknown> {
    // Simulation needs a source account that exists; any funded or unfunded
    // key works for reads, so use a throwaway and a fake sequence number.
    const source = new Account(Keypair.random().publicKey(), "0");
    const tx = new TransactionBuilder(source, { fee: BASE_FEE, networkPassphrase: this.passphrase })
      .addOperation(this.contract.call(method, ...args))
      .setTimeout(30)
      .build();
    const sim = await this.server.simulateTransaction(tx);
    if (rpc.Api.isSimulationError(sim)) throw new Error(`${method} simulation failed: ${sim.error}`);
    const retval = sim.result?.retval;
    return retval ? scValToNative(retval) : undefined;
  }

  async bountyForIssue(repo: string, issue: number): Promise<bigint | undefined> {
    const v = await this.view(
      "bounty_for_issue",
      nativeToScVal(repo, { type: "string" }),
      nativeToScVal(issue, { type: "u64" }),
    );
    return v === undefined || v === null ? undefined : BigInt(v as bigint);
  }

  async getBounty(id: bigint): Promise<Bounty | undefined> {
    const v = await this.view("get_bounty", nativeToScVal(id, { type: "u64" }));
    return v ? decodeBounty(v as Record<string, unknown>) : undefined;
  }

  /** Sign with the releaser key, submit, and wait for the result. */
  async release(signer: Keypair, id: bigint, pr: number, payouts: Payout[]): Promise<ReleaseResult> {
    const account = await this.server.getAccount(signer.publicKey());
    const tx = new TransactionBuilder(account, { fee: BASE_FEE, networkPassphrase: this.passphrase })
      .addOperation(
        this.contract.call(
          "release",
          nativeToScVal(id, { type: "u64" }),
          nativeToScVal(pr, { type: "u64" }),
          payoutsToScVal(payouts),
        ),
      )
      .setTimeout(60)
      .build();
    // Simulation fills in footprint, resource fees and the releaser's auth entry
    // (source-account auth, so no separate auth signing is needed).
    const prepared = await this.server.prepareTransaction(tx);
    prepared.sign(signer);
    const sent = await this.server.sendTransaction(prepared);
    if (sent.status === "ERROR" || sent.status === "TRY_AGAIN_LATER") {
      throw new Error(`release submit ${sent.status}: ${sent.errorResult?.toXDR("base64") ?? ""}`);
    }
    const final = await this.server.pollTransaction(sent.hash, { attempts: 30 });
    if (final.status !== rpc.Api.GetTransactionStatus.SUCCESS) {
      throw new Error(`release transaction ${sent.hash} ended with status ${final.status}`);
    }
    return { hash: sent.hash, ledger: final.ledger };
  }
}
