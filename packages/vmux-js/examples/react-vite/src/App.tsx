import { defineUiEvent, defineUiState } from "@vmux/sdk";
import { useSendUiEvent, useUiState } from "@vmux/sdk/react";

const TodoUiState = defineUiState<{
  items: Array<{ id: number; title: string; done: boolean }>;
  remaining: number;
}>({
  id: "todo_ui_state@1",
  initial: { items: [], remaining: 0 },
});

const AddTodo = defineUiEvent<{ title: string }>({ id: "add_todo@1" });
const ToggleTodo = defineUiEvent<{ id: number }>({ id: "toggle_todo@1" });

export function App() {
  const state = useUiState(TodoUiState);
  const addTodo = useSendUiEvent(AddTodo);
  const toggleTodo = useSendUiEvent(ToggleTodo);

  return (
    <main style={{ fontFamily: "system-ui", maxWidth: 560, margin: "40px auto", padding: 16 }}>
      <h1>Vmux React + Vite Starter</h1>
      <p>Remaining in Rust ECS: {state.remaining}</p>
      <button
        type="button"
        onClick={() => void addTodo({ title: `Task #${state.items.length + 1}` })}
      >
        Add Task
      </button>
      <ul>
        {state.items.map((item) => (
          <li key={item.id}>
            <label>
              <input
                type="checkbox"
                checked={item.done}
                onChange={() => void toggleTodo({ id: item.id })}
              />{" "}
              {item.title}
            </label>
          </li>
        ))}
      </ul>
    </main>
  );
}
