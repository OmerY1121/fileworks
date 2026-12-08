"use strict";

class SummaryReporter {
    onBegin(config, suite) {
        this.suite = suite;
    }

    onEnd(result) {
        const tests = this.suite ? this.suite.allTests() : [];

        const counts = {
            expected: 0,
            unexpected: 0,
            flaky: 0,
            skipped: 0
        };

        for (const test of tests) {
            counts[test.outcome()]++;
        }

        const blue = process.stdout.isTTY
            ? "\x1b[34m"
            : "";

        const reset = process.stdout.isTTY
            ? "\x1b[0m"
            : "";

        console.log("\n================================");
        console.log("FileWorks GUI Test Summary");
        console.log("================================");
        console.log(`Total:   ${tests.length}`);
        console.log(`${blue}Passed:  ${counts.expected}${reset}`);
        console.log(`Failed:  ${counts.unexpected}`);
        console.log(`Flaky:   ${counts.flaky}`);
        console.log(`Skipped: ${counts.skipped}`);
        console.log(`Status:  ${result.status.toUpperCase()}`);
        console.log("================================\n");
        const observed = {
            passed: 0, failed: 0, skipped: 0, filtered: 0, measured: 0,
            cancelled: 0, flaky: 0, todo: 0, unreported: 0
        };
        for (const test of tests) {
            if (!test.results.length) {
                observed.unreported++;
            } else if (test.results.at(-1).status === "interrupted") {
                observed.cancelled++;
            } else {
                const field = {expected: "passed", unexpected: "failed",
                    flaky: "flaky", skipped: "skipped"}[test.outcome()];
                if (field) observed[field]++;
                else observed.unreported++;
            }
        }
        console.log("FILEWORKS_TEST_COUNTS " + JSON.stringify(observed));
    }
}

module.exports = SummaryReporter;
