import { beforeEach, expect, test } from "vitest";
import { useUi } from "./ui";

beforeEach(() => useUi.setState({ route: { name: "home" }, back: [], forward: [], toasts: [] }));

test("going back and forward retraces pages", () => {
  const { go, goBack, goForward } = useUi.getState();
  go({ name: "songs" });
  go({ name: "songs" });
  go({ name: "album", id: 4 });
  expect(useUi.getState().back).toHaveLength(2);
  goBack();
  expect(useUi.getState().route).toEqual({ name: "songs" });
  goForward();
  expect(useUi.getState().route).toEqual({ name: "album", id: 4 });
  goBack();
  go({ name: "home" });
  expect(useUi.getState().forward).toEqual([]);
});

test("typing a search counts as one page", () => {
  const { go, goBack } = useUi.getState();
  for (const text of ["b", "bj", "bjo"]) go({ name: "search", text });
  goBack();
  expect(useUi.getState().route).toEqual({ name: "home" });
});

test("the same message is not stacked", () => {
  const { toast } = useUi.getState();
  toast("Saved");
  toast("Saved");
  expect(useUi.getState().toasts).toHaveLength(1);
});
