// Only the pinned library and this host adapter are evaluated as source.
// obimRequest is a JSON value, including the entire untrusted template.
var obimResult;
(async () => {
    const engine = knap.createEngine({
        filters: knap.standardFilters,
        allowRegex: false,
        limits: {
            maxTemplateLength: 262144,
            maxOutputLength: 524288,
            maxValueLength: 524288,
            maxOperations: 50000,
            maxDepth: 48,
        },
    });
    const { template, variables } = obimRequest;
    const { output, errors, warnings } = await engine.render(
        template, { variables }, { trimOutput: false }
    );
    const issue = errors[0] || warnings[0];
    obimResult = JSON.stringify(issue
        ? { error: `Line ${issue.line}, column ${issue.column}. ${issue.message.slice(0, 320)}` }
        : { output });
})().catch(() => {
    obimResult = JSON.stringify({ error: "Knap couldn’t render this template." });
});
