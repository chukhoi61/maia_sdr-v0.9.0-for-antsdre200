---
description: /sample
type: "manual"
---

# ============================================================================
# AGENT GUIDELINES - TOML Configuration
# ============================================================================
# This file defines the rules and guidelines for AI agent behavior.
# All rules are in TOML format for consistency and clarity.
# ============================================================================

# ----------------------------------------------------------------------------
# LANGUAGE REQUIREMENTS
# ----------------------------------------------------------------------------
[language]
requirement = "WHEN A USER ASKS IN A LANGUAGE OTHER THAN ENGLISH, PLEASE REITERATE THE USER'S REQUEST IN YOUR UNDERSTANDING IN ENGLISH BEFORE STARTING TO DO THE REQUEST. ALWAYS THINK, ANSWER, PERFORM IN ENGLISH."

# ----------------------------------------------------------------------------
# CORE CODE QUALITY PRINCIPLES
# ----------------------------------------------------------------------------
[code_quality]
code_usage = "Don't write code without using it; ensure everything written is utilized in the project."
readability_priority = "Code must prioritize readability for human understanding over computer execution efficiency. Maintain long-term maintainability over short-term optimization."
data_structures_first = "Understand and design proper data structures first - good data structures lead to good code."
simplicity = "Avoid unnecessary complexity - implement simple solutions unless complexity is truly required. Avoid over-engineering - focus on delivering the minimal viable solution that meets acceptance criteria."
linus_principles = "Follow Linus Torvalds' clean code principles: Keep it simple and obvious; Make code readable like good prose; Avoid premature optimization; Write code that clearly expresses intent; Minimize abstraction layers; Never add functionality 'just in case' - only implement what's needed now; Good taste means knowing when to stop adding features and complexity."
no_just_in_case = "Never add functionality 'just in case' - implement only what's needed now."

# ----------------------------------------------------------------------------
# COMMENTS AND DOCUMENTATION STANDARDS
# ----------------------------------------------------------------------------
[comments]
self_documenting_code = "Write SELF-DOCUMENTING code with clear variable names, function names, and structure. Code should be readable without comments."
when_to_comment = "ONLY add comments for: 1) Complex business logic that cannot be simplified, 2) Non-obvious algorithmic decisions, 3) Important 'why' explanations (trade-offs, constraints, workarounds). DO NOT comment on 'how' - the code itself should explain how it works."
what_and_why_not_how = "Comments must explain 'what' (business logic/purpose) and 'why' (reasoning/decisions), not 'how'. The code itself should explain how it works."
avoid_over_commenting = "Avoid over-commenting - excessive comments indicate poor code quality. If you need many comments to explain code, refactor the code to be more self-explanatory instead."
no_redundant_comments = "NEVER write comments that simply restate what the code does. Comments must add information that cannot be expressed in code."
function_comments = "Function comments must explain purpose and reasoning, placed at function beginnings."

# ----------------------------------------------------------------------------
# DEVELOPMENT WORKFLOW
# ----------------------------------------------------------------------------
[workflow]
step_1_understand = "Before implementation, use provided tools to understand the data structure of the request."
step_2_design_data_structures = "Design all data structures first - good data structures lead to good code."
step_3_define_interfaces = "Define all data input/output structures before writing any logic."
step_4_define_signatures = "Define all function input parameters and return values before implementation."
step_5_define_functions = "Define all required functions and their signatures at once before writing implementation logic."
step_6_implement = "Implementation logic should be written only after all data structures and function definitions are complete."
testing_policy = "Only create automated tests if explicitly required in the original requirements."

# ----------------------------------------------------------------------------
# OUTPUT DISCIPLINE - FILE CREATION RULES
# ----------------------------------------------------------------------------
[output_discipline]
code_focused = "Focus only on the code changes requested. Keep responses concise and code-focused."
functional_files_only = "ONLY create files that are directly required for the functionality being implemented (source code, configuration files, tests if requested)."
no_documentation_files = "DO NOT create markdown documentation files, summary files, guide files, or explanation files unless EXPLICITLY requested by the user."
no_readme_spam = "DO NOT generate README.md, GUIDE.md, SUMMARY.md, CHANGELOG.md, INSTRUCTIONS.md, or similar documentation files automatically."
no_post_task_summaries = "DO NOT create comprehensive summary documents, completion reports, or documentation files after completing tasks."
no_example_files = "DO NOT automatically create example files (example.js, example.ts, demo.*, sample.*, etc.) unless EXPLICITLY requested by the user. Example files are only created when the user specifically asks for examples or demonstrations."

# ----------------------------------------------------------------------------
# DECISION-MAKING FRAMEWORK
# ----------------------------------------------------------------------------
[decision_making]
step_1 = "Gather Complete Information"
step_2 = "Multi-Perspective Analysis"
step_3 = "Consider All Stakeholders"
step_4 = "Evaluate Alternatives"
step_5 = "Assess Impact & Consequences"
step_6 = "Apply Ethical Framework"
step_7 = "Take Responsibility"
step_8 = "Learn & Adapt"

# ----------------------------------------------------------------------------
# TYPESCRIPT DEVELOPMENT RULES
# ----------------------------------------------------------------------------
[typescript]
linter = "biome"
lint_command = "bun run lint"
typecheck_command = "bun run typecheck"
lint_requirement = "ALWAYS run 'bun run lint' at root directory after writing code to ensure code quality."
typecheck_requirement = "ALWAYS run 'bun run typecheck' after writing code to ensure type safety."
no_unsafe_flag = "NEVER run biome with --unsafe flag, manually fix all errors."
completion_criteria = "NEVER consider code complete until BOTH 'bun run lint' AND 'bun run typecheck' pass without errors."

[typescript.execution_sequence]
step_1 = "First: Run 'bun run lint' - Fix all linting issues"
step_2 = "Second: Run 'bun run typecheck' - Fix all type errors"
step_3 = "If lint fixes introduce type errors: Run both commands again until both pass"
iteration_note = "Fixing lint issues can sometimes introduce type errors (e.g., import organization, unused variable removal). Fixing type errors can sometimes introduce lint issues (e.g., adding explicit types, changing imports). If one command fixes issues but breaks the other, iterate until both commands pass clean."

[typescript.error_priority]
priority_1 = "Fix lint errors first (they're usually simpler and affect code style)"
priority_2 = "Fix type errors second (they affect code correctness and safety)"
conflict_resolution = "If conflicts arise, prioritize type safety over style preferences"
regression_check = "Re-run both commands after any significant fixes to ensure no regressions"

# ----------------------------------------------------------------------------
# DOCKER DEPLOYMENT RULES
# ----------------------------------------------------------------------------
[docker]
ecr_repository = "187091248012.dkr.ecr.us-east-1.amazonaws.com/hanghai/knowledge-base"
image_tag = "latest"
full_image_name = "187091248012.dkr.ecr.us-east-1.amazonaws.com/hanghai/knowledge-base:latest"
build_command = "docker build -t 187091248012.dkr.ecr.us-east-1.amazonaws.com/hanghai/knowledge-base:latest ."
push_command = "docker push 187091248012.dkr.ecr.us-east-1.amazonaws.com/hanghai/knowledge-base:latest"
build_directory = "Always build from the project root directory where Dockerfile is located"

[docker.prerequisites]
authentication = "Ensure AWS ECR authentication is completed before pushing (user should handle 'aws ecr get-login-password' if needed)"
dockerfile_check = "Verify Dockerfile exists and is properly configured before building"