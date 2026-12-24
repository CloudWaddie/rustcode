"""Report individual pytest and unittest outcomes to the editor."""
import json
import os
import sys
import time


def emit(file, name, status, duration=None, message=None, output=None):
    data = dict(file=os.path.abspath(file), name=name, status=status,
                duration=duration, message=message, output=output)
    print("@rust-code-test " + json.dumps(data, default=str),
          file=sys.__stdout__, flush=True)


class PytestEvents:
    comparison = None

    def pytest_assertrepr_compare(self, config, op, left, right):
        if op == "==":
            from reprlib import repr as saferepr
            self.comparison = saferepr(left), saferepr(right)

    def pytest_runtest_logstart(self, nodeid, location):
        self.comparison = None
        file, _, name = nodeid.partition("::")
        emit(file, name, "running")

    def pytest_runtest_logreport(self, report):
        rep = report
        if rep.when != "call" and rep.passed:
            return
        file, _, name = rep.nodeid.partition("::")
        status, message = rep.outcome, None
        if rep.failed:
            status = "failed" if rep.when == "call" else "errored"
            crash = getattr(rep.longrepr, "reprcrash", None)
            message = {"text": rep.longreprtext}
            if crash:
                message.update(file=os.path.abspath(crash.path), line=max(0, crash.lineno - 1))
            if self.comparison and "assert " in rep.longreprtext:
                message.update(actual=self.comparison[0], expected=self.comparison[1])
        emit(file, name, status, rep.duration * 1000, message,
                            rep.capstdout + rep.capstderr)


def run_unittest(targets):
    import importlib.util
    import traceback
    import unittest
    suite = unittest.TestSuite()
    modules = {}
    for target in targets:
        filename, name = target.split("::", 1)
        file = os.path.abspath(filename)
        if file not in modules:
            sys.path.insert(0, os.path.dirname(file))
            spec = importlib.util.spec_from_file_location("_tests_" + str(len(modules)), file)
            module = importlib.util.module_from_spec(spec)
            sys.modules[spec.name] = module
            spec.loader.exec_module(module)
            modules[file] = module
        group = unittest.defaultTestLoader.loadTestsFromName(name, modules[file])
        for test in group:
            test.info = (file, name)
            suite.addTest(test)

    class Result(unittest.TextTestResult):
        def startTest(self, test):
            self.start = time.perf_counter()
            emit(*test.info, "running")
            super().startTest(test)

        def finish(self, test, status, err=None):
            duration = (time.perf_counter() - self.start) * 1000
            message = None
            if err:
                message = {"text": "".join(traceback.format_exception(*err))}
                for frame in traceback.extract_tb(err[2]):
                    if os.path.abspath(frame.filename) == test.info[0]:
                        message.update(file=test.info[0], line=frame.lineno - 1)
            emit(*test.info, status, duration, message)

        def addSuccess(self, test):
            self.finish(test, "passed")
            super().addSuccess(test)

        def addFailure(self, test, err):
            self.finish(test, "failed", err)
            super().addFailure(test, err)

        def addError(self, test, err):
            self.finish(test, "errored", err)
            super().addError(test, err)

        def addSkip(self, test, reason):
            self.finish(test, "skipped")
            super().addSkip(test, reason)

        def addExpectedFailure(self, test, err):
            self.finish(test, "skipped")
            super().addExpectedFailure(test, err)

        def addUnexpectedSuccess(self, test):
            self.finish(test, "failed")
            super().addUnexpectedSuccess(test)

    return not unittest.TextTestRunner(resultclass=Result).run(suite).wasSuccessful()


if sys.argv[1] == "unittest":
    sys.exit(run_unittest(sys.argv[2:]))
import pytest
sys.exit(pytest.main(["--color=no", "--tb=short", "-q",
                      *sys.argv[2:]], plugins=[PytestEvents()]))
