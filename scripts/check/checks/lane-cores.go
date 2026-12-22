package checks

import (
	"os"
	"strconv"
)

// CargoLaneCores is how many jobs a host cargo lane runs, and so the CpuWeight of a
// lane that compiles the workspace. The job count is in no fingerprint, so capping it
// rebuilds nothing. Eight cost clippy nothing against 16: it averages about three
// cores (`docs/notes/check-cpu-contention.md` § "Capped jobs").
const CargoLaneCores = 8

// laneCoresCapped says whether the heavy tools keep to their lane's CpuWeight.
var laneCoresCapped bool

// CapLaneCores makes the heavy tools keep to their lane's CpuWeight, since a weight a
// tool ignores budgets nothing. For a run that shares the machine; CI never calls it.
func CapLaneCores() {
	laneCoresCapped = true
	if os.Getenv("CARGO_BUILD_JOBS") == "" {
		_ = os.Setenv("CARGO_BUILD_JOBS", strconv.Itoa(CargoLaneCores))
	}
}

// withCargoJobs gives a cargo command another job count than CargoLaneCores, for a
// lane with another CpuWeight.
func withCargoJobs(env []string, jobs int) []string {
	if !laneCoresCapped {
		return env
	}
	return append(env, "CARGO_BUILD_JOBS="+strconv.Itoa(jobs))
}
