import { describe, expect, it } from "vitest";
import { destinationName, isWithin, readAddress, vpnsFor, type Address } from "./destinations";

const read = (text: string) => readAddress(text) as Address;

describe("destinations", () => {
  it("reads what people copy from their programs", () => {
    expect(read("10.20.4.15:3306")).toEqual({ host: "10.20.4.15", port: 3306, kind: "mysql", url: null, hasPassword: false });
    expect(read(" postgres://report@10.20.8.30/sales ")).toMatchObject({ host: "10.20.8.30", port: 5432, kind: "postgres" });
    expect(read("jdbc:sqlserver://db.example.com:1434;database=sales")).toMatchObject({ host: "db.example.com", port: 1434, kind: "sqlserver" });
    expect(read("db.example.com")).toMatchObject({ port: null, kind: null });
    expect(read("db.example.com:9000")).toMatchObject({ port: 9000, kind: "other" });
  });

  it("drops a password, whatever is in it", () => {
    for (const link of ["mysql://kim:s3cret@DB.example.com:3307/x", "mysql://kim:p@ss,w:rd@db.example.com:3307/x", "mysql://kim:w:rd/1@db.example.com:3307/x"]) {
      const address = read(link);
      expect(address).toMatchObject({ host: "db.example.com", port: 3307, hasPassword: true });
      expect(JSON.stringify(address)).not.toMatch(/s3cret|w:rd/);
    }
    expect(read("https://kim:s3cret@rancher.example.com/").url).toBe("https://rancher.example.com/");
  });

  it("makes a page of a web address", () => {
    expect(read("https://Rancher.example.com/dashboard?a=1").url).toBe("https://rancher.example.com/dashboard?a=1");
    expect(read("10.20.4.9:8080").url).toBe("http://10.20.4.9:8080/");
    expect(read("10.20.4.9:8443").url).toBe("https://10.20.4.9:8443/");
    expect(read("http://10.20.4.9")).toMatchObject({ port: 80, url: "http://10.20.4.9/" });
    expect(read("http://10.20.4.9:443").url).toBe("http://10.20.4.9:443/");
  });

  it("isn't led astray by an @ after the address", () => {
    expect(read("https://rancher.example.com/login?who=kim@example.org")).toMatchObject({ host: "rancher.example.com", hasPassword: false });
  });

  it("says why it can't use an address", () => {
    const why = (text: string) => (readAddress(text) as { error: [string, string] }).error[1];
    expect(why("mongodb+srv://cluster.example.com")).toMatch(/hides/);
    expect(why("mongodb://a.example.com:27017,b.example.com:27017/x")).toMatch(/one server/);
    expect(why("10.0.0.1:3306,10.0.0.2:3306")).toMatch(/one server/);
    expect(why("localhost:3306")).toMatch(/own computer/);
    expect(why("127.0.0.1:3306")).toMatch(/own computer/);
    expect(why("ftp://files.example.com")).toMatch(/not supported/);
    expect(why("10.0.0.1:99999")).toMatch(/Port/);
    expect(why("two words")).toMatch(/Cannot read/);
    expect(readAddress("  ")).toBeNull();
  });

  it("finds the VPN only when the address shows it", () => {
    expect(isWithin("10.20.255.1", ["10.20.0.0/16"])).toBe(true);
    expect(isWithin("10.21.0.1", ["10.20.0.0/16"])).toBe(false);
    expect(isWithin("200.1.1.1", ["0.0.0.0/0"])).toBe(true);
    expect([isWithin("db.example.com", ["10.20.0.0/16"]), isWithin("10.20.0.1", [])]).toEqual([null, null]);
    const a = { id: "a", networks: ["10.20.0.0/16"] };
    const b = { id: "b", networks: ["0.0.0.0/0"] };
    expect(vpnsFor("10.20.0.1", [a, b])).toEqual(["a", "b"]);
    expect(vpnsFor("10.30.0.1", [a, b])).toEqual(["b"]);
    expect(vpnsFor("db.example.com", [a, b])).toEqual([]);
    expect(vpnsFor("db.example.com", [a])).toEqual(["a"]);
  });

  it("proposes a name that isn't taken", () => {
    const name = (...taken: string[]) => destinationName("redis", "10.0.0.1", 6379, "Office", taken);
    expect(name()).toBe("Redis 10.0.0.1");
    expect(name("redis 10.0.0.1")).toBe("Redis 10.0.0.1:6379");
    expect(name("Redis 10.0.0.1", "Redis 10.0.0.1:6379")).toBe("Redis 10.0.0.1 (Office)");
  });
});
