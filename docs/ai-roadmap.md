# AI integration roadmap

The **[active AI roadmap](https://github.com/PokeThatWizard/bis-agent-skills/blob/main/docs/roadmap.md)** lives in [BIS Agent Skills](https://github.com/PokeThatWizard/bis-agent-skills). Use that project for scenario authoring guidance, cross-domain trials, workflow automation and evaluation of MCP or Code Mode. Its [project history](https://github.com/PokeThatWizard/bis-agent-skills/blob/main/PROJECT_HISTORY.md) explains the move.

BIS owns the [product roadmap](roadmap.md), runtime behavior, configuration and API contracts, and the Rust Engineer tooling used to develop the simulator. The projects have independent milestones and releases. BIS remains runnable without an agent, skills, a model service or an MCP server.

## Historical studies in BIS

- [AI-01](ai-01.md) established the direct HTTP baseline. Its [runner](https://github.com/PokeThatWizard/business-integration-simulator/blob/a27507ccefbb1be6238b02218857a92119a60997/scripts/ai01_baseline.py) exercises reporting, isolation, retries, incomplete evidence and permissions.
- [AI-01.1](ai-01-1.md) examined autonomous authoring from an unfamiliar business case and OpenAPI document. The [Meadow Print study](https://github.com/PokeThatWizard/business-integration-simulator/blob/a27507ccefbb1be6238b02218857a92119a60997/experiments/ai-01-1/README.md) includes the original case, generated scenario, review key, independent client and replay instructions.

Use a source checkout for the scripts and fixtures. Keep these cases available for regression. Use fresh inputs for blind comparisons.

## Decision before implementation

Track proposals and their approval criteria in the [skills roadmap](https://github.com/PokeThatWizard/bis-agent-skills/blob/main/docs/roadmap.md#decision-before-implementation). If an experiment reveals a simulator gap, supply a synthetic reproduction, expected outcome and release version for separate [product review](../PROJECT_SPEC.md#independent-ai-integration-roadmap). Preserve the [replay requirements](../ENGINEERING_STRATEGY.md#agent-authored-scenarios) for any generated scenario.
