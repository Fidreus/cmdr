package main

import "cmdr/scripts/check/checks"

// pinToPrint answers the `--print-*` flags that let CI install the exact tool
// version a check pins, without duplicating the version in a workflow file.
func pinToPrint(flags *cliFlags) (string, bool) {
	switch {
	case flags.printNightly:
		return checks.NightlyToolchain(), true // cargo-udeps's nightly
	case flags.printCargoModules:
		return checks.CargoModulesVersion(), true // module-cycles's cargo-modules
	case flags.printNextest:
		return checks.NextestVersion, true // every nextest lane's cargo-nextest
	case flags.printCargoFuzz:
		return checks.CargoFuzzVersion(), true // the fuzz lane's cargo-fuzz
	}
	return "", false
}
