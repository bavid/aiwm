import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import { ConfirmProvider } from "../../../components/ConfirmProvider";
import { PersonaManager } from "./PersonaManager";

function setup() {
  const onClose = vi.fn();
  const done = async () => {};
  render(
    <ConfirmProvider>
      <PersonaManager personas={[]} onCreate={done} onUpdate={done} onDelete={done} onClose={onClose} />
    </ConfirmProvider>,
  );
  return onClose;
}

test("unsaved text can be discarded with the keyboard alone", async () => {
  const user = userEvent.setup();
  const onClose = setup();
  await user.keyboard("Kesh{Escape}");
  expect(screen.getByRole("button", { name: "Cancel" })).toHaveFocus();
  await user.tab();
  expect(screen.getByRole("button", { name: "Discard changes" })).toHaveFocus();
  await user.keyboard("{Enter}");
  expect(onClose).toHaveBeenCalledOnce();
});

test("Escape in the question keeps the text and asks only once", async () => {
  const user = userEvent.setup();
  const onClose = setup();
  await user.keyboard("Kesh{Escape}{Escape}");
  expect(screen.queryByRole("button", { name: "Discard changes" })).toBeNull();
  expect(screen.getByDisplayValue("Kesh")).toBeInTheDocument();
  expect(onClose).not.toHaveBeenCalled();
});
