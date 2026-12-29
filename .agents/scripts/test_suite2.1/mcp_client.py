"""
MCP client for test_suite2.

Connects to robot_brain via stdio using LINE-BASED JSON-RPC protocol.
Same protocol as Rust TestMcpClient — sends JSON + newline, reads line-by-line.
NO source code access — only the compiled binary is tested.
"""

import asyncio
import asyncio.subprocess
import json
import logging
import os
from pathlib import Path

logger = logging.getLogger(__name__)


class RobotBrainClient:
    """MCP client using robot_brain's line-based JSON-RPC protocol."""

    # Marker line the server emits (to stderr) once the stdio loop is live.
    # On Windows, requests written to the stdin pipe before this point can be
    # delayed until the next write arrives, so the client waits for the banner
    # before sending the initialize request.
    SERVER_READY_MARKER = "Server ready, listening on stdio"

    def __init__(self, server_path: Path):
        self.server_path = server_path
        self._process: asyncio.subprocess.Process | None = None
        self._request_id = 0
        self._workflow_retrieved = False
        self._memory_searched = False
        self._stderr_task: asyncio.Task | None = None
        self._stderr_ready: asyncio.Event | None = None
        self._recent_stderr: list[str] = []

    @classmethod
    async def connect(cls, server_path: Path | None = None) -> "RobotBrainClient":
        """Create and connect to robot_brain."""
        project_root = None
        if server_path is None:
            test_suite2_dir = Path(__file__).resolve().parent
            scripts_dir = test_suite2_dir.parent
            agents_dir = scripts_dir.parent
            project_root = agents_dir.parent
            for build_type in ["release", "debug"]:
                candidate = project_root / "target" / build_type / "robot_brain"
                if candidate.exists():
                    server_path = candidate
                    break
                exe_candidate = candidate.with_suffix(".exe")
                if exe_candidate.exists():
                    server_path = exe_candidate
                    break

        if server_path is None or not server_path.exists():
            raise FileNotFoundError(
                f"robot_brain binary not found\n"
                f"Searched:\n"
                f"  {project_root}/target/release/robot_brain\n"
                f"  {project_root}/target/release/robot_brain.exe\n"
                f"Build it: cd {project_root} && cargo build --release"
            )

        client = cls(server_path)
        await client.start()
        return client

    async def start(self) -> None:
        """Start robot_brain subprocess and complete MCP handshake."""
        self._process = await asyncio.create_subprocess_exec(
            str(self.server_path),
            stdin=asyncio.subprocess.PIPE,
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.PIPE,
            limit=10 * 1024 * 1024,
        )
        # Drain stderr continuously (prevents the stderr pipe buffer from
        # filling and blocking the server) and wait for the ready banner.
        self._stderr_ready = asyncio.Event()
        self._stderr_task = asyncio.create_task(self._drain_stderr())
        try:
            await asyncio.wait_for(self._stderr_ready.wait(), timeout=90.0)
        except TimeoutError:
            tail = " | ".join(self._recent_stderr[-10:])
            raise RuntimeError(
                f"Server did not become ready within 90s. Last stderr: {tail}"
            ) from None
        # Send initialize request (protocol version 2025-03-26, matching Rust client)
        init_id = await self._send(
            "initialize",
            {
                "protocolVersion": "2025-03-26",
                "capabilities": {"tools": {}},
                "clientInfo": {"name": "test_suite2", "version": "0.0.1"},
            },
        )
        # Send notifications/initialized (required by MCP spec)
        await self._send_notification("notifications/initialized", {})
        # Discard the initialize response
        await self._read_response_line(init_id)

    async def _drain_stderr(self) -> None:
        """Continuously read server stderr; sets the ready event on the banner."""
        process = self._process
        ready_event = self._stderr_ready
        if process is None or ready_event is None:
            return
        stderr = process.stderr
        if stderr is None:
            return
        # Opt-in full stderr capture for hang/crash diagnosis: set
        # ROBOT_BRAIN_STDERR_TEE=<path> to tee every server stderr line
        # to a file. Unset (default) keeps the in-memory 50-line tail only.
        tee_path = os.environ.get("ROBOT_BRAIN_STDERR_TEE")
        tee_file = open(tee_path, "a", encoding="utf-8") if tee_path else None
        try:
            while True:
                line = await stderr.readline()
                if not line:
                    break
                text = line.decode(errors="replace").rstrip("\n")
                self._recent_stderr.append(text)
                if len(self._recent_stderr) > 50:
                    self._recent_stderr.pop(0)
                if tee_file is not None:
                    tee_file.write(text + "\n")
                    tee_file.flush()
                if self.SERVER_READY_MARKER in text:
                    ready_event.set()
        finally:
            if tee_file is not None:
                tee_file.close()

    async def stop(self) -> None:
        """Stop robot_brain subprocess."""
        if self._process and self._process.returncode is None:
            self._process.terminate()
            try:
                await asyncio.wait_for(self._process.wait(), timeout=5.0)
            except TimeoutError:
                self._process.kill()
        if self._stderr_task is not None:
            self._stderr_task.cancel()
            try:
                await self._stderr_task
            except (asyncio.CancelledError, TimeoutError):
                logger.debug("stderr drain task stopped during client shutdown")

    async def get_workflow(self, purpose: str = "general") -> dict:
        """Call get_workflow (required before other tools)."""
        result = await self._call_tool_impl("get_workflow", {"purpose": purpose})
        self._workflow_retrieved = True
        return result

    async def search_memory_first(self, query: str = "test") -> dict:
        """Call search_memory (required after get_workflow)."""
        result = await self._call_tool_impl("search_memory", {"query": query})
        self._memory_searched = True
        return result

    async def call_tool(
        self, tool_name: str, params: dict, timeout: float = 30.0
    ) -> dict:
        """Call any MCP tool."""
        if not self._workflow_retrieved:
            raise RuntimeError("Must call get_workflow() first")
        if not self._memory_searched and tool_name != "search_memory":
            raise RuntimeError("Must call search_memory() first")
        return await self._call_tool_impl(tool_name, params, timeout)

    async def list_tools(self) -> list:
        """List all available tools."""
        list_id = await self._send("tools/list", {})
        response = await self._read_response_line(list_id, timeout=15.0)
        data = json.loads(response)
        return data["result"]["tools"]

    async def _send(self, method: str, params: dict) -> int:
        """Send a JSON-RPC request (line-based)."""
        self._request_id += 1
        request = json.dumps(
            {
                "jsonrpc": "2.0",
                "id": self._request_id,
                "method": method,
                "params": params,
            }
        )
        # Write JSON followed by newline (matching Rust client protocol)
        process = self._process
        if process is None:
            raise RuntimeError("Process not started")
        stdin = process.stdin
        if stdin is None:
            raise RuntimeError("Process stdin not available")
        stdin.write((request + "\n").encode())
        await stdin.drain()
        return self._request_id

    async def _send_notification(self, method: str, params: dict) -> None:
        """Send a notification (no response expected)."""
        notification = json.dumps(
            {
                "jsonrpc": "2.0",
                "method": method,
                "params": params,
            }
        )
        process = self._process
        if process is None:
            raise RuntimeError("Process not started")
        stdin = process.stdin
        if stdin is None:
            raise RuntimeError("Process stdin not available")
        stdin.write((notification + "\n").encode())
        await stdin.drain()

    async def _read_response_line(self, expected_id: int, timeout: float = 30.0) -> str:
        """Read one line from stdout that is the JSON-RPC response for expected_id."""
        process = self._process
        if process is None:
            raise RuntimeError("Process not started")
        stdout = process.stdout
        if stdout is None:
            raise RuntimeError("Process stdout not available")
        for _ in range(100):  # Safety limit
            try:
                line = await asyncio.wait_for(stdout.readline(), timeout=timeout)
            except TimeoutError:
                break
            line_str = line.decode().strip()
            try:
                data = json.loads(line_str)
            except json.JSONDecodeError:
                logger.debug("Skipped non-JSON line: %s", line_str[:200])
                continue
            if (
                isinstance(data, dict)
                and "jsonrpc" in data
                and data.get("id") == expected_id
            ):
                return line_str
            logger.debug("Skipped non-matching JSON-RPC line: %s", line_str[:200])
        stderr_tail = " | ".join(self._recent_stderr[-10:])
        raise RuntimeError(
            f"No JSON-RPC response received within {timeout}s. "
            f"Server may be hanging. Check robot_brain status. "
            f"Server stderr tail: {stderr_tail}"
        )

    async def _call_tool_impl(
        self, tool_name: str, params: dict, timeout: float = 30.0
    ) -> dict:
        """Call a tool and return the parsed result."""
        try:
            req_id = await self._send(
                "tools/call",
                {
                    "name": tool_name,
                    "arguments": params,
                },
            )
            response = await self._read_response_line(req_id, timeout=timeout)
            data = json.loads(response)
            # Check for error responses first (JSON-RPC error format)
            if "error" in data:
                return {
                    "error": True,
                    "error_message": data["error"].get("message", "Unknown error"),
                    "error_code": data["error"].get("code"),
                }
            # Handle null results - data.get returns None when key exists with null value
            result = data.get("result") or {}
            # MCP returns content as [{"type": "text", "text": "..."}]
            # The text field may contain a JSON string that needs parsing
            content = result.get("content")
            if content:
                text = content[0].get("text", "")
                if text:
                    try:
                        return json.loads(text)
                    except json.JSONDecodeError:
                        logger.debug(
                            "Failed to parse JSON from MCP response: %s",
                            str(text)[:200],
                        )
            return result
        except TimeoutError:
            raise RuntimeError(
                f"Tool '{tool_name}' timed out after {timeout}s. "
                f"Parameters: {params}. "
                f"Server may be stuck or the tool may be hanging."
            )
        except Exception as e:
            if "timed out" in str(e):
                raise
            raise RuntimeError(f"Tool '{tool_name}' failed: {e}")
