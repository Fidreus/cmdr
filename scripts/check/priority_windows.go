package main

// lowerPriority does nothing on Windows: only CI checks there, and CI keeps its priority.
func lowerPriority(int) {}
