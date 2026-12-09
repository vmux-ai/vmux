import { createVmuxClient, defineUiEvent, defineUiState } from "/sdk/index.js";

const TodoUiState = defineUiState({
  id: "todo_ui_state@1",
  initial: { items: [], filter: "all", remaining: 0, completed: 0 },
});

const AddTodo = defineUiEvent({ id: "add_todo@1" });
const ToggleTodo = defineUiEvent({ id: "toggle_todo@1" });
const DeleteTodo = defineUiEvent({ id: "delete_todo@1" });
const SetFilter = defineUiEvent({ id: "set_filter@1" });
const ClearCompleted = defineUiEvent({ id: "clear_completed@1" });

const client = createVmuxClient();
const badge = document.getElementById("transport-badge");
const form = document.getElementById("todo-form");
const input = document.getElementById("todo-input");
const list = document.getElementById("todo-list");
const remaining = document.getElementById("remaining");
const filters = document.getElementById("filters");
const clearDone = document.getElementById("clear-done");

badge.textContent = `transport: ${client.transportName}`;

function render(state) {
  remaining.textContent = `${state.remaining} remaining`;
  clearDone.hidden = state.completed === 0;
  for (const btn of filters.querySelectorAll("button")) {
    btn.classList.toggle("active", btn.dataset.filter === state.filter);
  }
  list.replaceChildren();
  if (state.items.length === 0) {
    const empty = document.createElement("div");
    empty.className = "empty";
    empty.textContent = "No tasks in this view.";
    list.append(empty);
    return;
  }
  for (const item of state.items) {
    const li = document.createElement("li");
    if (item.done) {
      li.className = "done";
    }
    const label = document.createElement("label");
    const checkbox = document.createElement("input");
    checkbox.type = "checkbox";
    checkbox.checked = Boolean(item.done);
    checkbox.addEventListener("change", () => {
      void client.send(ToggleTodo, { id: item.id });
    });
    const text = document.createElement("span");
    text.textContent = item.title;
    label.append(checkbox, text);

    const del = document.createElement("button");
    del.type = "button";
    del.className = "delete";
    del.textContent = "Remove";
    del.addEventListener("click", () => {
      void client.send(DeleteTodo, { id: item.id });
    });

    li.append(label, del);
    list.append(li);
  }
}

client.subscribe(TodoUiState, render);
render(client.getSnapshot(TodoUiState));
void client.ready();

form.addEventListener("submit", (event) => {
  event.preventDefault();
  const title = input.value.trim();
  if (!title) {
    return;
  }
  input.value = "";
  void client.send(AddTodo, { title });
});

filters.addEventListener("click", (event) => {
  const button = event.target.closest("button[data-filter]");
  if (!button) {
    return;
  }
  void client.send(SetFilter, { filter: button.dataset.filter });
});

clearDone.addEventListener("click", () => {
  void client.send(ClearCompleted, {});
});
