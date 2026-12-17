package io.github.namecallfilter.iris

/** Marks a test that needs what DroidSim lacks. `.github/scripts/e2e.sh` leaves it out. */
@Retention(AnnotationRetention.RUNTIME)
@Target(AnnotationTarget.FUNCTION)
internal annotation class EmulatorOnly
