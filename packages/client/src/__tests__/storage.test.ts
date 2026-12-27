import { describe, expect, it } from "vitest";
import { Credentials, type KVStore } from "../storage";

function memStore(init: Record<string, string> = {}): KVStore & { data: Map<string, string> } {
  const data = new Map(Object.entries(init));
  return {
    data,
    getItem: (k) => data.get(k) ?? null,
    setItem: (k, v) => void data.set(k, v),
    removeItem: (k) => void data.delete(k),
  };
}

describe("Credentials storage", () => {
  it("stores under the oriel. prefix", () => {
    const kv = memStore();
    new Credentials({ prefix: "oriel." }, kv).setToken("s1", "tok");
    expect([...kv.data.keys()]).toEqual(["oriel.token.s1"]);
  });
});
