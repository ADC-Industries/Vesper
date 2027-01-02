import { describe, expect, it } from "vitest";
import { RestClient } from "../rest";
import { SiteClient } from "./siteClient";

type Call = { url: string; method: string; body: unknown; headers: Record<string, string> };

describe("SiteClient.saveSettings", () => {
  it("sends whole settings: the unchanged fields as read, with If-Match", async () => {
    const calls: Call[] = [];
    const current = { enabled: true, joinMode: "code_or_approval", access: "open", adminPasswordSet: true, revision: "r7" };
    const fakeFetch = (async (url: string, init: RequestInit = {}) => {
      const method = init.method ?? "GET";
      calls.push({ url, method, body: init.body ? JSON.parse(String(init.body)) : undefined, headers: (init.headers ?? {}) as Record<string, string> });
      return new Response(JSON.stringify(method === "GET" ? current : { ...current, access: "operatorPcs", revision: "r8" }), { status: 200 });
    }) as unknown as typeof fetch;
    const s = new SiteClient(new RestClient({ baseUrl: "http://show:5555", token: () => null, fetch: fakeFetch }));
    await s.saveSettings({ access: "operatorPcs" }, "r7");
    const put = calls.find((c) => c.method === "PUT")!;
    expect(put.url).toBe("http://show:5555/api/v1/site/settings");
    expect(put.body).toEqual({ enabled: true, joinMode: "code_or_approval", access: "operatorPcs" });
    expect(Object.entries(put.headers).find(([k]) => k.toLowerCase() === "if-match")?.[1]).toContain("r7");
    await s.saveSettings({ joinMode: "approval" }, "r8");
    expect(calls.filter((c) => c.method === "PUT")[1]?.body).toEqual({ enabled: true, joinMode: "approval", access: "open" });
  });
});

describe("SiteClient.setName", () => {
  it("puts the trimmed name", async () => {
    const calls: Call[] = [];
    const fakeFetch = (async (url: string, init: RequestInit = {}) => {
      calls.push({ url, method: init.method ?? "GET", body: init.body ? JSON.parse(String(init.body)) : undefined, headers: {} });
      return new Response(JSON.stringify({ name: "Grace Fellowship" }), { status: 200 });
    }) as unknown as typeof fetch;
    const s = new SiteClient(new RestClient({ baseUrl: "http://show:5555", token: () => null, fetch: fakeFetch }));
    expect(await s.setName("  Grace Fellowship ")).toEqual({ name: "Grace Fellowship" });
    expect(calls).toEqual([{ url: "http://show:5555/api/v1/site/name", method: "PUT", body: { name: "Grace Fellowship" }, headers: {} }]);
  });
});

describe("SiteClient, acknowledged alerts", () => {
  it("sends the key in the body: it may hold anything", async () => {
    const calls: Call[] = [];
    const fakeFetch = (async (url: string, init: RequestInit = {}) => {
      calls.push({ url, method: init.method ?? "GET", body: init.body ? JSON.parse(String(init.body)) : undefined, headers: {} });
      return new Response("[]", { status: 200 });
    }) as unknown as typeof fetch;
    const s = new SiteClient(new RestClient({ baseUrl: "http://show:5555", token: () => null, fetch: fakeFetch }));
    const alert = { key: "cloud:self/library:late", text: "It is late.", machine: "Booth A" };
    await s.acknowledged();
    await s.acknowledge(alert);
    await s.undoAcknowledge(alert.key);
    const url = "http://show:5555/api/v1/site/alerts/acknowledged";
    expect(calls).toEqual([
      { url, method: "GET", body: undefined, headers: {} },
      { url, method: "POST", body: alert, headers: {} },
      { url: `${url}/undo`, method: "POST", body: { key: alert.key }, headers: {} },
    ]);
  });
});

describe("SiteClient, the phones", () => {
  it("adds one with its name, or without a body to say", async () => {
    const calls: Call[] = [];
    const fakeFetch = (async (url: string, init: RequestInit = {}) => {
      calls.push({ url, method: init.method ?? "GET", body: init.body ? JSON.parse(String(init.body)) : undefined, headers: {} });
      return new Response("{}", { status: 200 });
    }) as unknown as typeof fetch;
    const s = new SiteClient(new RestClient({ baseUrl: "http://show:5555", token: () => null, fetch: fakeFetch }));
    await s.addPhone(" Drums ");
    await s.addPhone("  ");
    await s.addPhone("Bass", "browser");
    await s.patchPhone("a b", { expiresMs: null });
    await s.newPhoneCode("a");
    expect(calls.map((c) => [c.method, c.url.replace("http://show:5555/api/v1", ""), c.body])).toEqual([
      ["POST", "/phones", { name: "Drums" }],
      ["POST", "/phones", {}],
      ["POST", "/phones", { name: "Bass", kind: "browser" }],
      ["PATCH", "/phones/a%20b", { expiresMs: null }],
      ["POST", "/phones/a/code", undefined],
    ]);
  });
});
