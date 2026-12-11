#include <CoreFoundation/CoreFoundation.h>
#include <IOKit/IOKitLib.h>
#include <mach/mach_time.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

extern CFDictionaryRef IOReportCopyAllChannels(uint64_t, uint64_t);
extern CFTypeRef IOReportCreateSubscription(void *, CFMutableDictionaryRef, CFMutableDictionaryRef *, uint64_t, CFTypeRef);
extern CFDictionaryRef IOReportCreateSamples(CFTypeRef, CFMutableDictionaryRef, CFTypeRef);
extern CFDictionaryRef IOReportCreateSamplesDelta(CFDictionaryRef, CFDictionaryRef, CFTypeRef);
extern CFStringRef IOReportChannelGetGroup(CFDictionaryRef);
extern CFStringRef IOReportChannelGetSubGroup(CFDictionaryRef);
extern CFStringRef IOReportChannelGetChannelName(CFDictionaryRef);
extern CFStringRef IOReportChannelGetUnitLabel(CFDictionaryRef);
extern int64_t IOReportSimpleGetIntegerValue(CFDictionaryRef, int);
extern int IOReportStateGetCount(CFDictionaryRef);
extern CFStringRef IOReportStateGetNameForIndex(CFDictionaryRef, int);
extern int64_t IOReportStateGetResidency(CFDictionaryRef, int);

static const CFStringRef channels = CFSTR("IOReportChannels");

static void copy_string(CFStringRef s, char *text, size_t size) {
    text[0] = 0;
    if (s) CFStringGetCString(s, text, size, kCFStringEncodingUTF8);
}

static void emit_string(const char *s) {
    putchar('"');
    for (const unsigned char *p = (const unsigned char *)s; *p; p++) {
        if (*p == '"' || *p == '\\') putchar('\\');
        if (*p >= 32) putchar(*p);
    }
    putchar('"');
}

static size_t gpu_table(double *freq, size_t max) {
    io_iterator_t nodes;
    if (IORegistryCreateIterator(kIOMainPortDefault, kIODeviceTreePlane, kIORegistryIterateRecursively, &nodes) != KERN_SUCCESS) return 0;
    CFTypeRef table = NULL;
    for (io_registry_entry_t node; (node = IOIteratorNext(nodes)) != 0;) {
        io_name_t name;
        if (IORegistryEntryGetNameInPlane(node, kIODeviceTreePlane, name) == KERN_SUCCESS
            && (!strcmp(name, "pmgr") || !strncmp(name, "pmgr@", 5))) {
            table = IORegistryEntryCreateCFProperty(node, CFSTR("voltage-states9"), NULL, 0);
        }
        IOObjectRelease(node);
        if (table) break;
    }
    IOObjectRelease(nodes);
    if (!table) return 0;
    size_t count = 0;
    if (CFGetTypeID(table) == CFDataGetTypeID()) {
        const UInt8 *p = CFDataGetBytePtr(table);
        size_t length = (size_t)CFDataGetLength(table) / 8U;
        for (size_t i = 0; i < length && i < max; i++) {
            uint32_t hz = 0;
            memcpy(&hz, p + i * 8U, sizeof(hz));
            if (i == 0 && hz != 0) break;
            if (i > 0 && hz / 1e6 <= freq[i - 1]) break;
            freq[count++] = hz / 1e6;
        }
        if (count != length) count = 0;
    }
    CFRelease(table);
    return count;
}

static int agx_util(void) {
    io_service_t gpu = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("AGXAccelerator"));
    if (!gpu) return -1;
    CFTypeRef stats = IORegistryEntryCreateCFProperty(gpu, CFSTR("PerformanceStatistics"), NULL, 0);
    IOObjectRelease(gpu);
    if (!stats) return -1;
    int percent = -1;
    if (CFGetTypeID(stats) == CFDictionaryGetTypeID()) {
        CFTypeRef value = CFDictionaryGetValue(stats, CFSTR("Device Utilization %"));
        if (value && CFGetTypeID(value) == CFNumberGetTypeID()) CFNumberGetValue(value, kCFNumberIntType, &percent);
    }
    CFRelease(stats);
    return percent;
}

static double joules_scale(const char *unit) {
    if (!strcmp(unit, "mJ")) return 1e-3;
    if (!strcmp(unit, "uJ") || !strcmp(unit, "µJ") || !strcmp(unit, "μJ")) return 1e-6;
    if (!strcmp(unit, "nJ")) return 1e-9;
    return 0;
}

static bool interesting(CFDictionaryRef item) {
    char group[80];
    copy_string(IOReportChannelGetGroup(item), group, sizeof(group));
    if (!strcmp(group, "Energy Model")) {
        char unit[20];
        copy_string(IOReportChannelGetUnitLabel(item), unit, sizeof(unit));
        return joules_scale(unit) > 0;
    }
    if (strcmp(group, "GPU Stats")) return false;
    char subgroup[100];
    copy_string(IOReportChannelGetSubGroup(item), subgroup, sizeof(subgroup));
    return strcasestr(subgroup, "performance state") != NULL;
}

static void emit(CFDictionaryRef delta, uint64_t start, uint64_t end, const double *frequency, size_t nfreq) {
    int agx = agx_util();
    double seconds = (end - start) / 1e9;
    printf("{\"start_ns\":%llu,\"end_ns\":%llu,\"agx_util_pct\":", (unsigned long long)start, (unsigned long long)end);
    if (agx >= 0 && agx <= 100) printf("%d", agx); else printf("null");
    printf(",\"energy\":[");
    CFArrayRef items = delta ? CFDictionaryGetValue(delta, channels) : NULL;
    CFIndex n = items ? CFArrayGetCount(items) : 0;
    bool emitted = false;
    for (CFIndex i = 0; i < n; i++) {
        CFDictionaryRef item = CFArrayGetValueAtIndex(items, i);
        char group[80], name[120], unit[20];
        copy_string(IOReportChannelGetGroup(item), group, sizeof(group));
        copy_string(IOReportChannelGetChannelName(item), name, sizeof(name));
        copy_string(IOReportChannelGetUnitLabel(item), unit, sizeof(unit));
        double scale = joules_scale(unit);
        if (strcmp(group, "Energy Model") || scale == 0 || seconds <= 0) continue;
        int64_t raw = IOReportSimpleGetIntegerValue(item, 0);
        if (raw < 0) continue;
        if (emitted) putchar(',');
        emitted = true;
        printf("{\"name\":");
        emit_string(name);
        printf(",\"unit\":");
        emit_string(unit);
        printf(",\"watts\":%.9f}", raw * scale / seconds);
    }
    printf("],\"gpu\":[");
    emitted = false;
    for (CFIndex i = 0; i < n; i++) {
        CFDictionaryRef item = CFArrayGetValueAtIndex(items, i);
        char group[80], name[120];
        copy_string(IOReportChannelGetGroup(item), group, sizeof(group));
        if (strcmp(group, "GPU Stats")) continue;
        copy_string(IOReportChannelGetChannelName(item), name, sizeof(name));
        int count = IOReportStateGetCount(item);
        if (count <= 0) continue;
        double total = 0, busy = 0, weighted = 0;
        bool matched = true;
        if (emitted) putchar(',');
        emitted = true;
        printf("{\"name\":");
        emit_string(name);
        printf(",\"states\":[");
        for (int state = 0; state < count; state++) {
            int64_t ticks = IOReportStateGetResidency(item, state);
            char label[80];
            copy_string(IOReportStateGetNameForIndex(item, state), label, sizeof(label));
            if (state > 0) putchar(',');
            emit_string(label);
            if (ticks < 0) { matched = false; continue; }
            total += ticks;
            if (!strcmp(label, "OFF") || !strcmp(label, "IDLE") || !strcmp(label, "DOWN")) continue;
            if (label[0] != 'P' || label[1] < '0' || label[1] > '9') { matched = false; continue; }
            char *stop;
            unsigned long level = strtoul(label + 1, &stop, 10);
            busy += ticks;
            if (*stop == 0 && level < nfreq) weighted += frequency[level] * ticks;
            else if (ticks > 0) matched = false;
        }
        printf("],\"util_pct\":");
        if (total > 0 && busy <= total) printf("%.6f", 100 * busy / total); else printf("null");
        printf(",\"active_mhz\":");
        if (matched && busy > 0 && weighted > 0) printf("%.3f", weighted / busy); else printf("null");
        putchar('}');
    }
    printf("]}\n");
    fflush(stdout);
}

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    unsigned long ms = strtoul(argv[1], NULL, 10);
    unsigned long count = strtoul(argv[2], NULL, 10);
    if (ms < 50 || ms > 10000) return 2;
    CFDictionaryRef all = IOReportCopyAllChannels(0, 0);
    if (!all) return 3;
    CFArrayRef list = CFDictionaryGetValue(all, channels);
    CFMutableArrayRef selected = CFArrayCreateMutable(NULL, 0, &kCFTypeArrayCallBacks);
    for (CFIndex i = 0; list && i < CFArrayGetCount(list); i++) {
        CFDictionaryRef item = CFArrayGetValueAtIndex(list, i);
        if (interesting(item)) CFArrayAppendValue(selected, item);
    }
    CFMutableDictionaryRef requested = CFDictionaryCreateMutableCopy(NULL, 0, all);
    CFDictionarySetValue(requested, channels, selected);
    CFMutableDictionaryRef subscribed = NULL;
    CFTypeRef subscription = IOReportCreateSubscription(NULL, requested, &subscribed, 0, NULL);
    CFRelease(selected);
    CFRelease(requested);
    CFRelease(all);
    if (!subscription || !subscribed) return 4;
    double freq[64] = {0};
    size_t nfreq = gpu_table(freq, sizeof(freq) / sizeof(*freq));
    CFDictionaryRef previous = IOReportCreateSamples(subscription, subscribed, NULL);
    uint64_t start = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
    if (!previous) return 5;
    for (unsigned long i = 0; count == 0 || i < count; i++) {
        usleep((useconds_t)(ms * 1000));
        CFDictionaryRef current = IOReportCreateSamples(subscription, subscribed, NULL);
        uint64_t end = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
        if (!current) return 5;
        CFDictionaryRef delta = IOReportCreateSamplesDelta(previous, current, NULL);
        emit(delta, start, end, freq, nfreq);
        if (delta) CFRelease(delta);
        CFRelease(previous);
        previous = current;
        start = end;
    }
    CFRelease(previous);
    CFRelease(subscribed);
    CFRelease(subscription);
    return 0;
}
