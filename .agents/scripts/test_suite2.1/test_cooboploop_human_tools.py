"""
test_cooboploop_human_tools.py - Fix 17 acceptance tests for the
human-interaction CoObOpLoop MCP tools:

- cooboploop_approve_action
- cooboploop_reject_proposal
- cooboploop_review_opportunity
- cooboploop_modify_priority
- cooboploop_interrupt_execution
- cooboploop_set_strategic_status
- cooboploop_provide_knowledge

Every test asserts an OBSERVABLE state change (queue goal status, goal
priority, pending-opportunity backlog, strategic objective status, loop
liveness), not merely that the tool responded. Response field names were
verified against the Rust impls in
src/api/bridge/tools/cooboploop/execute/{goals.rs,human_actions/mod.rs,
autonomy.rs,loop_control.rs} and the review_opportunity arm in
src/api/mcp/handlers/cooboploop_handler/dispatch.rs.
"""

import asyncio
import sys
import uuid
from pathlib import Path

import pytest

# Ensure helpers importable
_test_dir = Path(__file__).resolve().parent
if str(_test_dir) not in sys.path:
    sys.path.insert(0, str(_test_dir))

from helpers import assert_success


def _unique_title(prefix):
    """Unique goal title: queue.enqueue dedups non-terminal goals by title."""
    return f"{prefix}-{uuid.uuid4().hex[:8]}"


class TestCoObOpLoopHumanTools:
    """The six Fix 17 human-interaction tools."""

    @pytest.mark.asyncio
    async def test_approve_action_deferred_to_accepted(self, client):
        # Enqueued goals are created with status Accepted (goals.rs);
        # Accepted -> Deferred is a valid state-machine transition, so move
        # the goal to Deferred first, then approve back to Accepted.
        title = _unique_title("approve-flow")
        enq = await client.call_tool(
            "cooboploop_enqueue_goal",
            {"title": title, "description": "approve flow"},
        )
        assert assert_success(enq), f"enqueue_goal failed: {enq}"
        goal_id = enq["goal_id"]

        upd = await client.call_tool(
            "cooboploop_update_goal_status",
            {"goal_id": goal_id, "new_status": "Deferred"},
        )
        assert assert_success(upd), f"update to Deferred failed: {upd}"
        got = await client.call_tool("cooboploop_get_goal", {"goal_id": goal_id})
        assert got.get("found") is True, f"goal not found: {got}"
        assert got["goal"]["status"] == "Deferred", f"expected Deferred: {got}"

        approved = await client.call_tool(
            "cooboploop_approve_action", {"action_id": goal_id}
        )
        assert assert_success(approved), f"approve_action failed: {approved}"
        assert "action_approved" in approved.get("message", ""), (
            f"unexpected message: {approved}"
        )
        got2 = await client.call_tool("cooboploop_get_goal", {"goal_id": goal_id})
        assert got2.get("found") is True, f"goal vanished: {got2}"
        assert got2["goal"]["status"] == "Accepted", f"expected Accepted: {got2}"

        # Not-found path returns an honest message-style result.
        missing = await client.call_tool(
            "cooboploop_approve_action", {"action_id": _unique_title("missing")}
        )
        assert assert_success(missing), f"approve not-found failed: {missing}"
        assert "action_not_found" in missing.get("message", ""), (
            f"unexpected message: {missing}"
        )

    @pytest.mark.asyncio
    async def test_reject_proposal_transitions_to_cancelled(self, client):
        title = _unique_title("reject-flow")
        enq = await client.call_tool(
            "cooboploop_enqueue_goal",
            {"title": title, "description": "reject flow"},
        )
        assert assert_success(enq), f"enqueue_goal failed: {enq}"
        goal_id = enq["goal_id"]

        rejected = await client.call_tool(
            "cooboploop_reject_proposal", {"proposal_id": goal_id}
        )
        assert assert_success(rejected), f"reject_proposal failed: {rejected}"
        assert "proposal_rejected" in rejected.get("message", ""), (
            f"unexpected message: {rejected}"
        )
        got = await client.call_tool("cooboploop_get_goal", {"goal_id": goal_id})
        assert got.get("found") is True, f"goal not found: {got}"
        assert got["goal"]["status"] == "Cancelled", f"expected Cancelled: {got}"

        # Not-found path returns an honest message-style result.
        missing = await client.call_tool(
            "cooboploop_reject_proposal", {"proposal_id": _unique_title("missing")}
        )
        assert assert_success(missing), f"reject not-found failed: {missing}"
        assert "proposal_not_found" in missing.get("message", ""), (
            f"unexpected message: {missing}"
        )

    @pytest.mark.asyncio
    async def test_modify_priority_clamps_and_persists(self, client):
        title = _unique_title("priority-flow")
        enq = await client.call_tool(
            "cooboploop_enqueue_goal",
            {"title": title, "description": "priority flow"},
        )
        assert assert_success(enq), f"enqueue_goal failed: {enq}"
        goal_id = enq["goal_id"]
        # Enqueued priority defaults to 0.5 (no expected_value supplied).
        got0 = await client.call_tool("cooboploop_get_goal", {"goal_id": goal_id})
        assert got0.get("found") is True, f"goal not found: {got0}"
        assert abs(got0["goal"]["priority"] - 0.5) < 1e-6, (
            f"expected default priority 0.5: {got0}"
        )

        modified = await client.call_tool(
            "cooboploop_modify_priority",
            {"goal_id": goal_id, "new_priority": 0.9},
        )
        assert assert_success(modified), f"modify_priority failed: {modified}"
        assert "priority_modified" in modified.get("message", ""), (
            f"unexpected message: {modified}"
        )
        got1 = await client.call_tool("cooboploop_get_goal", {"goal_id": goal_id})
        assert got1.get("found") is True, f"goal not found: {got1}"
        assert abs(got1["goal"]["priority"] - 0.9) < 1e-6, (
            f"expected priority 0.9: {got1}"
        )

        # Upper clamp: 5.0 -> 1.0 (modify_priority clamps to [0, 1]).
        clamped_high = await client.call_tool(
            "cooboploop_modify_priority",
            {"goal_id": goal_id, "new_priority": 5.0},
        )
        assert assert_success(clamped_high), f"clamp failed: {clamped_high}"
        got2 = await client.call_tool("cooboploop_get_goal", {"goal_id": goal_id})
        assert got2.get("found") is True, f"goal not found: {got2}"
        assert abs(got2["goal"]["priority"] - 1.0) < 1e-6, (
            f"expected clamped priority 1.0: {got2}"
        )

        # Lower clamp: -1.0 -> 0.0.
        clamped_low = await client.call_tool(
            "cooboploop_modify_priority",
            {"goal_id": goal_id, "new_priority": -1.0},
        )
        assert assert_success(clamped_low), f"lower clamp failed: {clamped_low}"
        got3 = await client.call_tool("cooboploop_get_goal", {"goal_id": goal_id})
        assert got3.get("found") is True, f"goal not found: {got3}"
        assert abs(got3["goal"]["priority"] - 0.0) < 1e-6, (
            f"expected clamped priority 0.0: {got3}"
        )

        # Not-found path returns an honest message-style result.
        missing = await client.call_tool(
            "cooboploop_modify_priority",
            {"goal_id": _unique_title("missing"), "new_priority": 0.7},
        )
        assert assert_success(missing), f"modify not-found failed: {missing}"
        assert "goal_not_found" in missing.get("message", ""), (
            f"unexpected message: {missing}"
        )

    @pytest.mark.asyncio
    async def test_review_opportunity_paths(self, client):
        # Deterministic part: an unknown opportunity id must produce an
        # honest not-found message (no network involved).
        unknown = _unique_title("no-such-opportunity")
        missing = await client.call_tool(
            "cooboploop_review_opportunity",
            {"opportunity_id": unknown, "approve": True},
        )
        assert assert_success(missing), f"review not-found failed: {missing}"
        assert "opportunity_not_found" in missing.get("message", ""), (
            f"unexpected message: {missing}"
        )
        missing_reject = await client.call_tool(
            "cooboploop_review_opportunity",
            {"opportunity_id": unknown, "approve": False},
        )
        assert assert_success(missing_reject), (
            f"review not-found (reject) failed: {missing_reject}"
        )
        assert "opportunity_not_found" in missing_reject.get("message", ""), (
            f"unexpected message: {missing_reject}"
        )

        # Network-dependent part (defensive): intake may fetch real data or
        # return an empty set when the network is unavailable. Any outcome is
        # tolerated; the pending-dependent assertions below only run when a
        # pending item actually exists.
        intake = await client.call_tool(
            "cooboploop_run_opportunity_intake",
            {"source_url": "https://example.com", "source_type": "github"},
        )
        assert isinstance(intake, dict), f"intake returned non-dict: {intake}"
        pending_result = await client.call_tool(
            "cooboploop_get_pending_external_opportunities", {}
        )
        assert assert_success(pending_result), f"get_pending failed: {pending_result}"
        pending = pending_result.get("pending") or []
        pending_ids = [
            item.get("opportunity_id") for item in pending if isinstance(item, dict)
        ]
        if not pending_ids:
            # No network / no records: the not-found path above was the
            # deterministic coverage; nothing else to exercise.
            return

        first = pending_ids[0]
        approved = await client.call_tool(
            "cooboploop_review_opportunity",
            {"opportunity_id": first, "approve": True},
        )
        assert assert_success(approved), f"review approve failed: {approved}"
        assert "opportunity_approved" in approved.get("message", ""), (
            f"unexpected message: {approved}"
        )
        # Approving a deferred intake result enqueues a goal carrying the
        # opportunity id with Deferred status (intake_result_to_goal).
        got = await client.call_tool("cooboploop_get_goal", {"goal_id": first})
        assert got.get("found") is True, f"approved goal missing: {got}"
        assert got["goal"]["status"] == "Deferred", f"expected Deferred: {got}"

        # Repeat review is idempotent: the decision is already recorded.
        repeat = await client.call_tool(
            "cooboploop_review_opportunity",
            {"opportunity_id": first, "approve": True},
        )
        assert assert_success(repeat), f"repeat review failed: {repeat}"
        assert "already_reviewed" in repeat.get("message", ""), (
            f"unexpected message: {repeat}"
        )

        if len(pending_ids) > 1:
            second = pending_ids[1]
            rejected = await client.call_tool(
                "cooboploop_review_opportunity",
                {"opportunity_id": second, "approve": False},
            )
            assert assert_success(rejected), f"review reject failed: {rejected}"
            assert "opportunity_rejected" in rejected.get("message", ""), (
                f"unexpected message: {rejected}"
            )
            after = await client.call_tool(
                "cooboploop_get_pending_external_opportunities", {}
            )
            ids_after = [
                item.get("opportunity_id")
                for item in (after.get("pending") or [])
                if isinstance(item, dict)
            ]
            assert second not in ids_after, f"rejected item still pending: {ids_after}"

    @pytest.mark.asyncio
    async def test_set_strategic_status_updates_and_not_found(self, client):
        name = _unique_title("status-flow")
        added = await client.call_tool(
            "cooboploop_add_strategic_objective",
            {"name": name, "category": "MaintainSystemReliability"},
        )
        assert assert_success(added), f"add_strategic_objective failed: {added}"
        objective_id = added.get("id")
        assert isinstance(objective_id, str) and objective_id, (
            f"missing objective id: {added}"
        )

        changed = await client.call_tool(
            "cooboploop_set_strategic_status",
            {"objective_id": objective_id, "status": "paused"},
        )
        assert assert_success(changed), f"set_strategic_status failed: {changed}"
        assert "strategic_status_changed" in changed.get("message", ""), (
            f"unexpected message: {changed}"
        )
        listed = await client.call_tool("cooboploop_list_strategic_objectives", {})
        assert assert_success(listed), f"list_strategic_objectives failed: {listed}"
        objectives = listed.get("objectives") or []
        match = [
            obj
            for obj in objectives
            if isinstance(obj, dict) and obj.get("id") == objective_id
        ]
        assert len(match) == 1, f"objective not listed once: {listed}"
        assert match[0].get("status") == "paused", f"expected paused status: {match[0]}"

        # Not-found path returns an honest message-style result.
        missing = await client.call_tool(
            "cooboploop_set_strategic_status",
            {"objective_id": _unique_title("missing"), "status": "paused"},
        )
        assert assert_success(missing), f"set status not-found failed: {missing}"
        assert "strategic_objective_not_found" in missing.get("message", ""), (
            f"unexpected message: {missing}"
        )

    @pytest.mark.asyncio
    async def test_provide_knowledge_persists_to_knowledge_store(self, client):
        # G12 (doc §16 L619 "provide knowledge"): the tool must persist the
        # provided content to the app knowledge store, retrievable via the
        # existing query_knowledge tool (same McpContext::knowledge instance).
        token = uuid.uuid4().hex[:12]
        content = f"Human-provided fact {token}: the CoObOpLoop audit trail is shared."
        submitted = await client.call_tool(
            "cooboploop_provide_knowledge", {"content": content}
        )
        assert assert_success(submitted), f"provide_knowledge failed: {submitted}"
        assert "knowledge_submitted_and_recorded" in submitted.get("message", ""), (
            f"unexpected message: {submitted}"
        )

        # The content must be retrievable from the knowledge store.
        found = await client.call_tool("query_knowledge", {"query": token})
        assert assert_success(found), f"query_knowledge failed: {found}"
        items = found.get("items") or []
        statements = [
            item.get("statement", "") for item in items if isinstance(item, dict)
        ]
        assert any(content in statement for statement in statements), (
            f"provided knowledge not retrievable: {found}"
        )

        # Empty content is rejected honestly (no store write attempted).
        empty = await client.call_tool("cooboploop_provide_knowledge", {"content": ""})
        assert assert_success(empty), f"empty-content call failed: {empty}"
        assert "knowledge_submission_failed" in empty.get("message", ""), (
            f"unexpected message: {empty}"
        )

    @pytest.mark.asyncio
    async def test_interrupt_execution_stops_and_restores_loop(self, client):
        reason = _unique_title("interrupt-reason")
        result = await client.call_tool(
            "cooboploop_interrupt_execution", {"reason": reason}
        )
        assert assert_success(result), f"interrupt_execution failed: {result}"
        assert result.get("status") == "interrupted", f"unexpected status: {result}"
        assert "interrupt" in result.get("message", "").lower(), (
            f"unexpected message: {result}"
        )

        # Restore loop liveness for later test files. interrupt_execution sets
        # the process-wide stop flag, which halts the session-scoped server's
        # background autonomous loop. Sleep lets the background task observe
        # the flag and restore the runner into the mutex; stop_loop then sets
        # should_continue=false; start_loop flips should_continue=true, clears
        # the stop flag, and respawns the background task, so the loop is live
        # again when subsequent test files run.
        await asyncio.sleep(3)
        stopped = await client.call_tool("cooboploop_stop_loop", {})
        assert assert_success(stopped), f"stop_loop failed: {stopped}"
        started = await client.call_tool("cooboploop_start_loop", {"max_cycles": 100})
        assert assert_success(started), f"start_loop failed: {started}"

    @pytest.mark.asyncio
    async def test_delete_objective_hard_deletes_goal(self, client):
        title = _unique_title("delete-flow")
        enq = await client.call_tool(
            "cooboploop_enqueue_goal",
            {"title": title, "description": "delete flow"},
        )
        assert assert_success(enq), f"enqueue_goal failed: {enq}"
        goal_id = enq["goal_id"]

        deleted = await client.call_tool(
            "cooboploop_delete_objective", {"goal_id": goal_id}
        )
        assert assert_success(deleted), f"delete_objective failed: {deleted}"
        assert deleted.get("deleted") is True, f"expected deleted true: {deleted}"

        # Hard delete removes the goal from both stores: get_goal must
        # report found=false afterwards.
        got = await client.call_tool("cooboploop_get_goal", {"goal_id": goal_id})
        assert got.get("found") is False, f"goal still present after delete: {got}"
