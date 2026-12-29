"""
test_validation.py - Chapter 30 Testing & Validation MCP tools.

Covers the nine testing_* tools against the live robot_brain server
with one fast MCP call per test (gate time-budget friendly):
- testing_run_validation_suite (cognitive, architecture, continuous)
- testing_run_benchmarks (memory)
- testing_run_performance (latency)
- testing_get_test_history
- testing_get_benchmark_history
- testing_list_failures
- testing_run_regression_check
- testing_run_replay
- testing_run_architecture_validation
"""

import sys
import uuid
from pathlib import Path

import pytest

# Ensure helpers importable
_test_dir = Path(__file__).resolve().parent
if str(_test_dir) not in sys.path:
    sys.path.insert(0, str(_test_dir))

from helpers import assert_success

# ------------------------------------------------------------------
# testing_run_validation_suite
# ------------------------------------------------------------------


class TestRunValidationSuite:
    """Run the key Chapter 30 validation suites (one call each)."""

    @pytest.mark.asyncio
    async def test_suite_cognitive(self, client):
        result = await client.call_tool(
            "testing_run_validation_suite", {"suite": "cognitive"}
        )
        assert assert_success(result), f"validation suite cognitive failed: {result}"
        data = result
        assert data["suite"] == "cognitive"
        assert "report" in data
        assert data["report"]["total"] > 0

    @pytest.mark.asyncio
    async def test_suite_architecture(self, client):
        result = await client.call_tool(
            "testing_run_validation_suite", {"suite": "architecture"}
        )
        assert assert_success(result), f"validation suite architecture failed: {result}"
        data = result
        assert data["suite"] == "architecture"
        # is_aligned is environment-dependent (live schema state), so
        # assert its type, not its value; checks always runs real ones.
        assert isinstance(data["report"]["is_aligned"], bool)
        assert data["report"]["checks"]

    @pytest.mark.asyncio
    async def test_suite_continuous(self, client):
        result = await client.call_tool(
            "testing_run_validation_suite", {"suite": "continuous"}
        )
        assert assert_success(result), f"validation suite continuous failed: {result}"
        data = result
        assert data["suite"] == "continuous"
        assert "report" in data
        assert data["report"]["checks_run"] > 0


# ------------------------------------------------------------------
# testing_run_benchmarks
# ------------------------------------------------------------------


class TestRunBenchmarks:
    """Run the fast memory benchmark category."""

    @pytest.mark.asyncio
    async def test_benchmark_memory(self, client):
        result = await client.call_tool(
            "testing_run_benchmarks", {"category": "memory"}
        )
        assert assert_success(result), f"benchmark memory failed: {result}"
        data = result
        assert data["category"] == "memory"
        assert data["metric"] == "search_latency_ms"
        assert "value" in data


# ------------------------------------------------------------------
# testing_run_performance
# ------------------------------------------------------------------


class TestRunPerformance:
    """Run the fast latency performance measurement."""

    @pytest.mark.asyncio
    async def test_performance_latency(self, client):
        result = await client.call_tool(
            "testing_run_performance", {"operation": "latency"}
        )
        assert assert_success(result), f"performance latency failed: {result}"


# ------------------------------------------------------------------
# testing_get_test_history
# ------------------------------------------------------------------


class TestGetTestHistory:
    """List recorded test runs."""

    @pytest.mark.asyncio
    async def test_history_with_limit(self, client):
        result = await client.call_tool("testing_get_test_history", {"limit": 5})
        assert assert_success(result), f"test history limit failed: {result}"


# ------------------------------------------------------------------
# testing_get_benchmark_history
# ------------------------------------------------------------------


class TestGetBenchmarkHistory:
    """List recorded benchmark measurements."""

    @pytest.mark.asyncio
    async def test_benchmark_history_memory(self, client):
        result = await client.call_tool(
            "testing_get_benchmark_history",
            {
                "category": "memory",
                "metric": "search_latency_ms",
                "limit": 5,
            },
        )
        assert assert_success(result), f"benchmark history failed: {result}"


# ------------------------------------------------------------------
# testing_list_failures
# ------------------------------------------------------------------


class TestListFailures:
    """List recorded failures."""

    @pytest.mark.asyncio
    async def test_failures_unresolved_only(self, client):
        result = await client.call_tool(
            "testing_list_failures",
            {"limit": 5, "unresolved_only": True},
        )
        assert assert_success(result), f"list failures unresolved failed: {result}"


# ------------------------------------------------------------------
# testing_run_regression_check
# ------------------------------------------------------------------


class TestRunRegressionCheck:
    """Regression detection between test runs."""

    @pytest.mark.asyncio
    async def test_regression_check_unknown_run(self, client):
        # A fabricated run id is not in test_runs, so the tool must
        # respond with a clean documented error rather than crashing.
        result = await client.call_tool(
            "testing_run_regression_check",
            {"current_run_id": str(uuid.uuid4())},
        )
        assert assert_success(result) or result.get("error") is not None


# ------------------------------------------------------------------
# testing_run_replay
# ------------------------------------------------------------------


class TestRunReplay:
    """Deterministic replay of cognitive traces."""

    @pytest.mark.asyncio
    async def test_replay_single_step(self, client):
        trace_id = f"val-replay-{uuid.uuid4()}"
        memory_id = str(uuid.uuid4())
        result = await client.call_tool(
            "testing_run_replay",
            {
                "trace_id": trace_id,
                "steps": [
                    {
                        "op": "store_memory",
                        "id": memory_id,
                        "content": "replay fixture content",
                    }
                ],
            },
        )
        assert assert_success(result), f"replay failed: {result}"
        data = result
        assert data["trace_id"] == trace_id
        assert data["steps_replayed"] == 1


# ------------------------------------------------------------------
# testing_run_architecture_validation
# ------------------------------------------------------------------


class TestRunArchitectureValidation:
    """Architecture validation against the live schema."""

    @pytest.mark.asyncio
    async def test_architecture_validation(self, client):
        result = await client.call_tool("testing_run_architecture_validation", {})
        assert assert_success(result), f"architecture validation failed: {result}"
        data = result
        assert isinstance(data["checks"], list)
        assert data["checks"]  # at least the schema version check
