---
description: /enhance [prompt user request]
type: "manual"
---

You must use the enhance-prompt tool first. After receiving the enhanced prompt result from this tool, process the user's request based on that enhanced prompt output. This is a mandatory workflow - always call enhance-prompt before handling any request.

In subsequent conversation turns, you must also use the enhance-prompt tool before processing each request. When calling the tool in follow-up turns, include the `last_context` parameter with a summary of the previous conversation context to help understand what the user was working on. This ensures continuity and context-awareness across the entire conversation.