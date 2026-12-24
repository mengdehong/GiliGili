package io.github.giligili.lab.overlaybench;

import android.app.Activity;
import android.content.Intent;
import android.content.IntentFilter;
import android.os.BatteryManager;
import android.os.Build;
import android.os.PowerMonitor;
import android.os.health.SystemHealthManager;

/** Separate device counters from app timing. No rail names or UID breakdown. */
final class PowerProbe {
    private int rails = -1;
    private int consumers = -1;
    private int status = -1; // older than API 35
    private BatterySample before;

    void start(Activity activity) {
        if (Build.VERSION.SDK_INT >= 35) discover(activity);
    }

    @android.annotation.TargetApi(35)
    private void discover(Activity activity) {
        status = -2; // missing result
        try {
            SystemHealthManager manager = activity.getSystemService(SystemHealthManager.class);
            if (manager == null) return;
            manager.getSupportedPowerMonitors(activity.getMainExecutor(), monitors -> {
                rails = consumers = 0;
                for (PowerMonitor monitor : monitors) {
                    switch (monitor.getType()) {
                        case PowerMonitor.POWER_MONITOR_TYPE_MEASUREMENT -> rails++;
                        case PowerMonitor.POWER_MONITOR_TYPE_CONSUMER -> consumers++;
                    }
                }
                status = 1;
            });
        } catch (RuntimeException unavailable) {
            status = -3;
        }
    }

    private record BatterySample(int plugged, int current, int charge, long energy) {
        static BatterySample read(Activity activity) {
            try {
                BatteryManager bm = activity.getSystemService(BatteryManager.class);
                if (bm == null) return null;
                Intent state = activity.registerReceiver(null, new IntentFilter(Intent.ACTION_BATTERY_CHANGED));
                return new BatterySample(
                        state == null ? -1 : state.getIntExtra(BatteryManager.EXTRA_PLUGGED, -1),
                        bm.getIntProperty(BatteryManager.BATTERY_PROPERTY_CURRENT_NOW),
                        bm.getIntProperty(BatteryManager.BATTERY_PROPERTY_CHARGE_COUNTER),
                        bm.getLongProperty(BatteryManager.BATTERY_PROPERTY_ENERGY_COUNTER));
            } catch (RuntimeException unavailable) {
                return null;
            }
        }
    }

    void begin(Activity activity) {
        before = BatterySample.read(activity);
    }

    String report(Activity activity) {
        String body = " power_status=" + status + " power_rails=" + rails + " power_consumers=" + consumers;
        if (before == null) return body;
        BatterySample after = BatterySample.read(activity);
        if (after == null) return body;
        body += " plugged_before=" + before.plugged + " plugged_after=" + after.plugged;
        if (before.current != Integer.MIN_VALUE && after.current != Integer.MIN_VALUE) {
            body += " current_start_ua=" + before.current + " current_end_ua=" + after.current;
        }
        if (before.charge >= 0 && after.charge >= 0) body += " charge_delta_uah=" + (after.charge - before.charge);
        if (before.energy >= 0 && after.energy >= 0) body += " energy_delta_nwh=" + (after.energy - before.energy);
        return body;
    }
}
