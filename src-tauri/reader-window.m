#import <Cocoa/Cocoa.h>
#import <CoreGraphics/CoreGraphics.h>
#include <time.h>
static __weak NSWindow *target;
static id monitor;
static BOOL sent;
static void (*emit)(const char *);
double reader_clock(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1000000.0; }
static void event(const char *name, NSEvent *wheel) {
    NSWindow *w = target;
    if (!w)
        return;
    double ms = reader_clock();
    char line[512];
    snprintf(line, sizeof(line),
             "{\"ms\":%.6f,\"kind\":\"%s\",\"active\":%d,\"key\":%d,\"visible\":%d,\"unoccluded\":%"
             "d,\"dx\":%.4f,\"dy\":%.4f,\"precise\":%d,\"phase\":%lu,\"momentum\":%lu}",
             ms, name, NSApp.active, w.keyWindow, w.visible,
             !!(w.occlusionState & NSWindowOcclusionStateVisible), wheel.scrollingDeltaX,
             wheel.scrollingDeltaY, wheel.hasPreciseScrollingDeltas, (unsigned long)wheel.phase,
             (unsigned long)wheel.momentumPhase);
    emit(line);
}
void reader_install(void *raw, void (*sink)(const char *)) {
    NSWindow *w = (__bridge NSWindow *)raw;
    dispatch_async(dispatch_get_main_queue(), ^{
      if (!w || target)
          return;
      target = w;
      emit = sink;
      monitor = [NSEvent
          addLocalMonitorForEventsMatchingMask:NSEventMaskScrollWheel | NSEventMaskLeftMouseDown |
                                               NSEventMaskRightMouseDown | NSEventMaskOtherMouseDown
                                       handler:^NSEvent *(NSEvent *e) {
                                         if (target && e.window == target) {
                                             if (e.type == NSEventTypeScrollWheel)
                                                 event("local-wheel", e);
                                             else
                                                 event(e.type == NSEventTypeLeftMouseDown
                                                           ? "left-down"
                                                       : e.type == NSEventTypeRightMouseDown
                                                           ? "right-down"
                                                           : "other-down",
                                                       nil);
                                         }
                                         return e;
                                       }];
      for (NSString *n in @[
               NSWindowDidBecomeKeyNotification, NSWindowDidResignKeyNotification,
               NSWindowDidChangeOcclusionStateNotification,
               NSApplicationDidBecomeActiveNotification, NSApplicationDidResignActiveNotification
           ]) {
          id sender = [n hasPrefix:@"NSApplication"] ? (id)NSApp : (id)w;
          [NSNotificationCenter.defaultCenter addObserverForName:n
                                                          object:sender
                                                           queue:nil
                                                      usingBlock:^(NSNotification *note) {
                                                        event(note.name.UTF8String, nil);
                                                      }];
      }
      event(monitor ? "installed" : "monitor-unavailable", nil);
    });
}
// Positive control only. No CGEventPost, event tap, cursor movement or global observer.
void reader_control(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
      NSWindow *w = target;
      if (!w || sent || !w.visible || !(w.occlusionState & NSWindowOcclusionStateVisible)) {
          event("control-rejected", nil);
          return;
      }
      sent = YES;
      NSView *root = w.contentView;
      // In background mode only the last two pixels are on screen.
      CGFloat x = w.ignoresMouseEvents ? NSMaxX(root.bounds) - 1 : NSMidX(root.bounds);
      NSPoint p = NSMakePoint(x, NSMidY(root.bounds));
      NSView *hit = [root hitTest:[root convertPoint:p toView:root.superview]];
      if (!hit || hit.window != w) {
          event("no-local-hit", nil);
          return;
      }
      NSPoint point = [w convertPointToScreen:[root convertPoint:p toView:nil]];
      CGEventRef cg = CGEventCreateScrollWheelEvent(NULL, kCGScrollEventUnitPixel, 1, 212);
      if (!cg) {
          event("no-wheel", nil);
          return;
      }
      CGEventSetLocation(
          cg, CGPointMake(point.x, NSMaxY(NSScreen.screens.firstObject.frame) - point.y));
      CGEventSetIntegerValueField(cg, kCGMouseEventWindowUnderMousePointer, w.windowNumber);
      CGEventSetIntegerValueField(cg, kCGMouseEventWindowUnderMousePointerThatCanHandleThisEvent,
                                  w.windowNumber);
      NSEvent *wheel = [NSEvent eventWithCGEvent:cg];
      event("control-wheel", wheel);
      [hit scrollWheel:wheel];
      CFRelease(cg);
    });
}

// Debug only. A narrow exposed strip gives WK real window occlusion changes
// without activating the app, accepting input or covering the working area.
void reader_background(void *raw) {
    NSWindow *w = (__bridge NSWindow *)raw;
    NSRect screen = NSScreen.screens.firstObject.frame;
    w.ignoresMouseEvents = YES;
    w.hasShadow = NO;
    [w setFrameOrigin:NSMakePoint(NSMinX(screen)-NSWidth(w.frame)+2, NSMidY(screen)-NSHeight(w.frame)/2)];
    for (NSScreen *other in NSScreen.screens) {
        if (NSWidth(NSIntersectionRect(w.frame, other.frame)) > 2) {
            fprintf(stderr, "Background reader test requires a free left screen edge.\n");
            exit(1);
        }
    }
    [w orderFrontRegardless];
    NSUserDefaults *defaults = NSUserDefaults.standardUserDefaults;
    NSString *key = @"AppleShowScrollBars";
    NSDictionary *config = @{
        @"pid": @(NSProcessInfo.processInfo.processIdentifier),
        @"argument": [defaults volatileDomainForName:NSArgumentDomain][key] ?: NSNull.null,
        @"effective": [defaults objectForKey:key] ?: NSNull.null,
        @"preferred": NSScroller.preferredScrollerStyle == NSScrollerStyleOverlay ? @"overlay" : @"legacy",
        @"dpr": @(w.backingScaleFactor), @"screen": NSStringFromRect(w.screen.frame),
        @"frame": NSStringFromRect(w.frame)
    };
    NSData *data = [NSJSONSerialization dataWithJSONObject:config options:0 error:nil];
    printf("SCROLLER %.*s\n", (int)data.length, (const char *)data.bytes);
    fflush(stdout);
}
