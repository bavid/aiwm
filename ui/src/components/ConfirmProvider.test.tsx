import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import { useConfirm } from "../lib/use-confirm";
import { ConfirmProvider } from "./ConfirmProvider";

function DeleteButton({ action, onDone }: { action: () => Promise<void>; onDone: (ok: boolean) => void }) {
  const confirm = useConfirm();
  const ask = async () =>
    onDone(
      await confirm({ title: "Delete it?", body: "Gone for good.", confirmLabel: "Delete", action }),
    );
  return <button onClick={() => void ask()}>Open</button>;
}

function setup(action: () => Promise<void>) {
  const onDone = vi.fn();
  render(
    <ConfirmProvider>
      <DeleteButton action={action} onDone={onDone} />
    </ConfirmProvider>,
  );
  return onDone;
}

test("cancelling runs nothing and answers false", async () => {
  const action = vi.fn(async () => {});
  const onDone = setup(action);
  await userEvent.click(screen.getByText("Open"));
  await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(action).not.toHaveBeenCalled();
  expect(onDone).toHaveBeenCalledWith(false);
});

test("confirming runs the action, then closes and answers true", async () => {
  const action = vi.fn(async () => {});
  const onDone = setup(action);
  await userEvent.click(screen.getByText("Open"));
  await userEvent.click(screen.getByRole("button", { name: "Delete" }));
  expect(action).toHaveBeenCalledOnce();
  expect(onDone).toHaveBeenCalledWith(true);
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
});

test("a failed action keeps the dialog open with the reason, ready to retry", async () => {
  const action = vi.fn<() => Promise<void>>().mockRejectedValueOnce("file is in use").mockResolvedValue();
  const onDone = setup(action);
  await userEvent.click(screen.getByText("Open"));
  await userEvent.click(screen.getByRole("button", { name: "Delete" }));
  expect(screen.getByRole("alert")).toHaveTextContent("file is in use");
  expect(onDone).not.toHaveBeenCalled();
  await userEvent.click(screen.getByRole("button", { name: "Delete" }));
  expect(onDone).toHaveBeenCalledWith(true);
});
