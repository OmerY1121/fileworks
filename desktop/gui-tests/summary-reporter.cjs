"use strict";

class SummaryReporter {
    onBegin(config, suite) {
        this.suite = suite;
    }

    onEnd(result) {
        const tests = this.suite.allTests();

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
    }
}

module.exports = SummaryReporter;
