// No test may reach the network: a stray call fails loudly (AC-016-52, AC-016-97).
globalThis.fetch = () => {
  throw new Error("network disabled in tests");
};
