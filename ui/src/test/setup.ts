import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

afterEach(cleanup);

// jsdom has no layout, so the browser APIs built on it are missing. These
// stand-ins do the part our components rely on and nothing more.

class NoopObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
  takeRecords() {
    return [];
  }
}
Object.assign(globalThis, {
  IntersectionObserver: NoopObserver,
  ResizeObserver: NoopObserver,
});

Element.prototype.scrollIntoView = () => {};
Element.prototype.scrollTo = () => {};

if (!HTMLDialogElement.prototype.showModal) {
  HTMLDialogElement.prototype.showModal = function showModal() {
    this.open = true;
  };
  HTMLDialogElement.prototype.close = function close() {
    if (!this.open) return;
    this.open = false;
    this.dispatchEvent(new Event("close"));
  };
}

// There is no core to stream render progress from; the hook treats a missing
// WebSocket as "no live progress".
Object.assign(globalThis, {
  WebSocket: class {
    constructor() {
      throw new Error("no WebSocket in tests");
    }
  },
});
