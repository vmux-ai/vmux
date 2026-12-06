# VM and Docker

Vmux includes a **built-in Apple Silicon Linux VM and Docker runtime**, removing the need for external desktop container managers.

![Apple Silicon Linux VM and Docker container workspace in Vmux Desktop](/screenshots/containers-vm.png)

## Built-In Linux VM and Navigation Hierarchy

- Runs a native Linux guest VM with Docker on Apple Silicon macOS.
- Side sheet exposes the hierarchy **VM → Docker → Containers → Compose group → container** (`vmux://vm/docker/containers/.../info` and `.../logs`), preserving surface and breadcrumb identity across selections.
- Displays VM status, CPU, memory, and shared folders; resource settings are configurable while the VM is stopped.

## Lifecycle and Compose Controls

- First visit boots the VM automatically; manual stops persist across page navigation.
- Independent start/pause controls operate at three levels: entire VM, Compose group, or individual container.
- Starting a Compose service automatically boots required dependencies and waits for readiness while keeping top-level VM controls responsive.
- Guest disks, containers, and saved container names persist across VM shutdowns.

## Standard Docker Compatibility and CLI

- Standard `docker build`, `docker run`, `docker create`, and `docker compose up` commands work directly against the Vmux Docker daemon; containers and Compose groups are discovered automatically without manual registration.
- `vmux container start` starts the engine and prints its Docker host configuration; `vmux container status` reports connection state and runtime logs.
- Background refresh errors preserve the last known inventory and surface diagnostics without blocking recovery controls.

## Port Forwarding and Ownership

- Wildcard guest bindings (such as `-p 8080:80`) automatically forward to `localhost` on macOS for direct inspection in Vmux Browser. Explicit guest-loopback bindings (`-p 127.0.0.1:8080:80`) are not automatically forwarded.
- Closing the VM page keeps containers running. Quitting the GUI stops its owned VM; CLI-started engines and separate profiles remain independent.
