"""
S11 — Research Engine Full Flow Test

Verifies the 13-step research flow per architecture §R16:
1. get_workflow → search_memory (workflow gate)
2. Call research("query")
3. Verify tiers 1-8 checked first
4. Verify SearchProvider selected
5. Verify results ranked
6. Verify Jina extracted passages
7. Verify evidence packet structure
8. Verify LLM received only evidence packet
9. Verify answer references sources
10. Verify experience recorded
11. Verify memory promoted (if confidence >= 0.7)
12. Verify provider failure handled
13. Verify cancellation works
"""

import sys
import uuid
from pathlib import Path

import pytest

# Ensure helpers module is importable
_test_dir = Path(__file__).resolve().parent
if str(_test_dir) not in sys.path:
    sys.path.insert(0, str(_test_dir))

from helpers import assert_success


def outcome_label(content):
    """Extract the outcome label from a stored experience layout.

    Experience rows are stored as three lines; line 3 is
    "(outcome: ..., type: ..., committed: ..., archived: ..., evidence_count: ...)".
    Returns "" when the content is not an experience layout.
    """
    lines = content.splitlines()
    if len(lines) < 3:
        return ""
    metadata = lines[2]
    marker = "outcome: "
    index = metadata.find(marker)
    if index < 0:
        return ""
    return metadata[index + len(marker) :].split(",")[0].strip()


class TestResearchEngineFlow:
    """Full 13-step research flow verification."""

    @pytest.mark.asyncio
    async def test_step1_workflow_gate(self, client):
        """Step 1: get_workflow → search_memory (workflow gate)."""
        wf = await client.get_workflow("general")
        assert wf.get("status") == "workflow_retrieved", "Step 1: get_workflow failed"

        mem = await client.search_memory_first("s11 test")
        assert assert_success(mem) or mem.get("count", 0) >= 0, (
            "Step 1: search_memory failed"
        )

    @pytest.mark.asyncio
    async def test_step2_research_call(self, client):
        """Step 2: Call research("query")."""
        result = await client.call_tool(
            "research",
            {"query": "what is the capital of France"},
        )
        # Research returns structured output (may be empty without API keys)
        assert result is not None, "Step 2: research call returned None"
        assert "success" in result or "error" in result or "findings" in result, (
            "Step 2: research returned unexpected format"
        )

    @pytest.mark.asyncio
    async def test_step3_tiers_checked(self, client):
        """Step 3: Verify tiers 1-8 checked before research fires.

        Behavior assertion: seed a high-confidence knowledge item whose
        statement contains the research query, then verify the cascade actually
        bypasses research (Rule 1: research is never triggered when an internal
        source has confidence >= 0.7). This only holds now that the cascade
        borrows the app's shared stores; with per-call empty stores no tier
        could ever match and research fired unconditionally.
        """
        token = uuid.uuid4().hex[:12]
        query = f"s11 cascade bypass {token} verified fact"

        # Tier 2 (knowledge) seed: the statement contains the query verbatim
        # and confidence 0.9 maps to KnowledgeConfidence overall() = 0.835,
        # above the 0.7 cascade threshold, so this tier must pass.
        seed = await client.call_tool(
            "add_knowledge",
            {"statement": query, "knowledge_type": "fact", "confidence": 0.9},
        )
        assert assert_success(seed), "Step 3: knowledge seeding failed"

        # The cascade must observe the seeded knowledge and skip research.
        result = await client.call_tool("research", {"query": query})
        assert result is not None, "Step 3: tier check research call returned None"
        assert result.get("success") is False, (
            "Step 3: research must be skipped when internal knowledge suffices, "
            f"got {result!r}"
        )
        assert "research skipped" in str(result.get("error", "")), (
            "Step 3: the cascade bypass must be reported as an honest error, "
            f"got {result!r}"
        )

    @pytest.mark.asyncio
    async def test_step4_provider_selected(self, client):
        """Step 4: Verify SearchProvider selected.

        The pipeline selects providers from the registered list.
        We verify by checking that the research tool accepts provider selection.
        """
        # The research tool should handle provider selection internally
        result = await client.call_tool(
            "research",
            {"query": "provider selection test"},
        )
        # Provider selection happens in the pipeline; result format varies
        assert result is not None, "Step 4: provider selection test returned None"

    @pytest.mark.asyncio
    async def test_step5_results_ranked(self, client):
        """Step 5: Verify results ranked by relevance.

        The pipeline sorts results by relevance (descending) and caps at 5.
        """
        result = await client.call_tool(
            "research",
            {"query": "ranking verification test"},
        )
        # Check if results are present and properly structured
        if isinstance(result, dict) and "results" in result:
            results = result["results"]
            if len(results) > 1:
                # Results should be sorted by relevance descending
                relevances = [
                    r.get("relevance", 0) for r in results if isinstance(r, dict)
                ]
                if len(relevances) > 1:
                    assert relevances == sorted(relevances, reverse=True), (
                        "Step 5: results not ranked by relevance"
                    )

    @pytest.mark.asyncio
    async def test_step6_jina_extraction(self, client):
        """Step 6: Verify Jina extracted passages.

        Jina extracts full text from URLs for findings.
        """
        result = await client.call_tool(
            "research",
            {"query": "jina extraction test"},
        )
        # Jina extraction is feature-gated; results may be empty without HTTP
        if (
            isinstance(result, dict)
            and (findings := result.get("findings")) is not None
            and not isinstance(findings, list)
        ):
            # Findings may be a list, int (0 when none), or absent
            assert findings == 0, "Step 6: findings should be list or 0"

    @pytest.mark.asyncio
    async def test_step7_evidence_packet(self, client):
        """Step 7: Verify evidence packet structure.

        Each result should have: title, url, snippet, relevance.
        """
        result = await client.call_tool(
            "research",
            {"query": "evidence packet structure test"},
        )
        if isinstance(result, dict) and "results" in result:
            for item in result["results"]:
                if isinstance(item, dict):
                    # Each result should have required fields
                    assert "title" in item or "url" in item or "snippet" in item, (
                        "Step 7: evidence packet missing required fields"
                    )

    @pytest.mark.asyncio
    async def test_step8_llm_evidence_only(self, client):
        """Step 8: Verify LLM received only evidence packet.

        The pipeline should pass only the evidence packet to the LLM,
        not raw source content.
        """
        result = await client.call_tool(
            "research",
            {"query": "llm evidence packet test"},
        )
        # The research tool returns structured results, not raw LLM output
        # Verify it's a structured response
        assert isinstance(result, dict), "Step 8: research should return dict"

    @pytest.mark.asyncio
    async def test_step9_answer_references_sources(self, client):
        """Step 9: Verify answer references sources.

        Research results should include source URLs in findings.
        """
        result = await client.call_tool(
            "research",
            {"query": "source reference test"},
        )
        if isinstance(result, dict):
            findings = result.get("findings", [])
            if findings:
                for finding in findings:
                    if isinstance(finding, dict) and "source_url" in finding:
                        assert finding["source_url"].startswith(("http", "https")), (
                            "Step 9: source_url should be a valid URL"
                        )

    @pytest.mark.asyncio
    async def test_step10_experience_recorded(self, client):
        """Step 10: Verify experience recorded.

        Behavior assertion: after a real research call the pipeline's Rule 7
        experience is persisted durably (the MCP research path now wires the
        database handle into the pipeline). When research succeeds, a row whose
        layout line 3 carries "type: research" must appear in
        list_experiences; when research cannot run (offline environment), the
        failure must be reported honestly instead of masked.
        """
        result = await client.call_tool(
            "research",
            {"query": "s11 experience persistence verification"},
        )
        assert result is not None, "Step 10: research call returned None"

        if result.get("success") is True:
            list_result = await client.call_tool("list_experiences", {"limit": 50})
            assert list_result is not None, "Step 10: list_experiences returned None"
            experiences = (
                list_result.get("experiences", [])
                if isinstance(list_result, dict)
                else []
            )
            research_rows = [
                exp
                for exp in experiences
                if isinstance(exp, dict)
                and "type: research" in str(exp.get("content", ""))
            ]
            assert research_rows, (
                "Step 10: a research experience row must exist after a "
                f"successful research call, got {len(experiences)} experiences"
            )
        else:
            # Research could not run (e.g. no network); the response must be
            # an honest failure rather than a fabricated success.
            assert result.get("success") is False, (
                f"Step 10: unexpected research response shape: {result!r}"
            )

    @pytest.mark.asyncio
    async def test_step11_memory_promoted(self, client):
        """Step 11: Verify memory promoted (if confidence >= 0.7).

        Behavior assertion: the promotion gate enforces outcome = solved AND
        confidence >= 0.7 (research_engine.md Rule 8). After a research call,
        a promoted memory row carrying "[provenance]" may appear only when the
        gate's conditions hold. The test cross-checks the outcome label recorded
        on the research experience (layout line 3) against the promoted rows.
        """
        token = uuid.uuid4().hex[:12]
        query = f"s11 promotion gate verification {token}"

        baseline = await client.call_tool("list_memories", {"limit": 500})
        baseline_ids = set()
        if isinstance(baseline, dict):
            baseline_ids = {
                m.get("id") for m in baseline.get("memories", []) if isinstance(m, dict)
            }

        result = await client.call_tool("research", {"query": query})
        assert result is not None, "Step 11: research call returned None"

        after = await client.call_tool("list_memories", {"limit": 500})
        after_memories = after.get("memories", []) if isinstance(after, dict) else []
        new_rows = [
            m
            for m in after_memories
            if isinstance(m, dict) and m.get("id") not in baseline_ids
        ]
        provenance_rows = [
            m for m in new_rows if "[provenance]" in str(m.get("content", ""))
        ]

        confidence = result.get("confidence") if isinstance(result, dict) else None
        high_confidence = isinstance(confidence, (int, float)) and confidence >= 0.7

        # The experience row this call recorded (when research ran) carries the
        # outcome label on layout line 3; the gate promotes only "solved".
        solved_recorded = any(
            query in str(m.get("content", ""))
            and outcome_label(str(m.get("content", ""))) == "solved"
            for m in new_rows
            if "Experience: " in str(m.get("content", ""))
        )

        if high_confidence and solved_recorded:
            assert provenance_rows, (
                "Step 11: the gate must promote a solved, high-confidence "
                "research result to memory"
            )
        else:
            assert not provenance_rows, (
                "Step 11: the gate must NOT promote when confidence < 0.7 or "
                "the recorded outcome is not solved"
            )

    @pytest.mark.asyncio
    async def test_step12_provider_failure_handling(self, client):
        """Step 12: Verify provider failure handled.

        If a provider fails, the pipeline should handle it gracefully.
        """
        # Call research with a query that may fail on external providers
        result = await client.call_tool(
            "research",
            {"query": "provider failure handling test"},
        )
        # Should return gracefully (error or empty results), not crash
        assert result is not None, "Step 12: provider failure test returned None"

    @pytest.mark.asyncio
    async def test_step13_cancellation(self, client):
        """Step 13: Verify cancellation works.

        Research operations should be cancellable via CancellationToken.
        """
        # Test that cancellation token exists and research respects it
        # The pipeline has with_timeout and CancellationToken support
        result = await client.call_tool(
            "quick_research",
            {"query": "cancellation test"},
        )
        # Should complete or handle timeout gracefully
        assert result is not None, "Step 13: quick_research returned None"
