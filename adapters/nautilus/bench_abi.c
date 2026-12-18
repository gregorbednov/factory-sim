/* Linux benchmark for the v1 C ABI with the same ST program as BenchmarkTank. */
#define _POSIX_C_SOURCE 200809L
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

extern uint32_t plc_version(char *, uint32_t);
extern int32_t plc_create(const char *, uint32_t, uint64_t *, char *, uint32_t);
extern int32_t plc_destroy(uint64_t, char *, uint32_t);
extern int32_t plc_scan(uint64_t, uint64_t, double *, uint32_t, char *, uint32_t);

static const char config[] =
    "{\"clock_hz\":120,\"period_ticks\":3,\"program\":"
    "\"PROGRAM Main\\nVAR_EXTERNAL Level, Heat : REAL; END_VAR\\n"
    "VAR Delay : TON; END_VAR\\nDelay(IN := Level > 50.0, PT := T#50ms);\\n"
    "IF Delay.Q THEN Heat := 35.0; ELSE Heat := 0.0; END_IF;\\nEND_PROGRAM\","
    "\"bindings\":[{\"signal\":\"Level\",\"direction\":\"sensor\",\"value_type\":\"float\"},"
    "{\"signal\":\"Heat\",\"direction\":\"actuator\",\"value_type\":\"float\"}]}";

static uint64_t monotonic_ns(void) {
    struct timespec time;
    if (clock_gettime(CLOCK_MONOTONIC, &time) != 0) {
        perror("clock_gettime");
        exit(EXIT_FAILURE);
    }
    return (uint64_t)time.tv_sec * 1000000000 + (uint64_t)time.tv_nsec;
}

static void check(int32_t status, const char *error) {
    if (status != 0) {
        fprintf(stderr, "%s\n", error);
        exit(EXIT_FAILURE);
    }
}

int main(void) {
    char error[1024] = {0};
    char revision[41] = {0};
    if (plc_version(revision, 40) != 1) {
        fputs("expected Nautilus ABI v1\n", stderr);
        return EXIT_FAILURE;
    }

    uint64_t handle;
    double image[2] = {75.0, 0.0};
    check(plc_create(config, sizeof(config) - 1, &handle, error, sizeof(error)), error);
    for (uint64_t tick = 3; tick <= 9; tick += 3) {
        check(plc_scan(handle, tick, image, 2, error, sizeof(error)), error);
        if (image[1] != (tick == 9 ? 35.0 : 0.0)) {
            fputs("unexpected timer output during warmup\n", stderr);
            return EXIT_FAILURE;
        }
    }

    const uint64_t scans = 300000;
    uint64_t start = monotonic_ns();
    for (uint64_t scan = 1; scan <= scans; ++scan) {
        check(plc_scan(handle, 9 + 3 * scan, image, 2, error, sizeof(error)), error);
    }
    uint64_t scan_ns = monotonic_ns() - start;
    check(plc_destroy(handle, error, sizeof(error)), error);
    if (image[1] != 35.0) {
        fputs("unexpected final heater output\n", stderr);
        return EXIT_FAILURE;
    }

    const uint64_t lifecycles = 2000;
    start = monotonic_ns();
    for (uint64_t i = 0; i < lifecycles; ++i) {
        check(plc_create(config, sizeof(config) - 1, &handle, error, sizeof(error)), error);
        check(plc_destroy(handle, error, sizeof(error)), error);
    }
    uint64_t lifecycle_ns = monotonic_ns() - start;
    printf("{\"nautilus_revision\":\"%s\",\"scans\":%" PRIu64 ",\"scan_ns\":%" PRIu64
           ",\"lifecycles\":%" PRIu64 ",\"lifecycle_ns\":%" PRIu64 "}\n",
           revision, scans, scan_ns, lifecycles, lifecycle_ns);
    return EXIT_SUCCESS;
}
