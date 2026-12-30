#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

// AppKit owns the event loop. Deliver actions on the next turn to avoid re-entering egui.
typedef void (*Notify)(int);
static Notify notify;
static void postAction(int action) {
    dispatch_async(dispatch_get_main_queue(), ^{ if (notify) notify(action); });
}
static NSWindow *namedWindow(NSString *name) {
    for (NSWindow *window in NSApp.windows)
        if ([window.title isEqualToString:name]) return window;
    return nil;
}

void oce_choose_export(const char *directory, const char *filename, bool json,
                       void *state, void (*done)(void *, const char *)) {
    NSString *folder = [NSString stringWithUTF8String:directory];
    NSString *name = [NSString stringWithUTF8String:filename];
    // Start the sheet outside the egui update so AppKit can change focus safely.
    dispatch_async(dispatch_get_main_queue(), ^{
        NSWindow *owner = namedWindow(@"OCE");
        if (!owner || owner.attachedSheet) {
            done(state, "");
            return;
        }
        NSSavePanel *panel = [NSSavePanel savePanel];
        panel.prompt = @"选择";
        panel.canCreateDirectories = YES;
        if (@available(macOS 11.0, *)) {
            panel.allowedContentTypes = @[json ? UTTypeJSON : UTTypeCommaSeparatedText];
        }
        if (folder.length) panel.directoryURL = [NSURL fileURLWithPath:folder isDirectory:YES];
        panel.nameFieldStringValue = name;
        panel.extensionHidden = NO;
        [panel beginSheetModalForWindow:owner completionHandler:^(NSModalResponse result) {
            done(state, result == NSModalResponseOK ? (panel.URL.path.UTF8String ?: "") : NULL);
        }];
    });
}

// A system backdrop per visible card, behind the transparent Metal content.
// The sibling views never intercept pointer events or change winit's content view.
@interface OCEGlass : NSVisualEffectView
@end
@implementation OCEGlass
- (NSView *)hitTest:(NSPoint)point { return nil; }
@end

static __weak NSWindow *glassWindow;
static NSMutableArray<OCEGlass *> *glassCards;
static NSImage *cardMask(void) {
    static NSImage *mask;
    if (!mask) {
        mask = [NSImage imageWithSize:NSMakeSize(32,32) flipped:NO drawingHandler:^BOOL(NSRect rect) {
            [NSColor.blackColor setFill];
            [[NSBezierPath bezierPathWithRoundedRect:rect xRadius:14 yRadius:14] fill];
            return YES;
        }];
        mask.capInsets = NSEdgeInsetsMake(15,15,15,15);
        mask.resizingMode = NSImageResizingModeStretch;
    }
    return mask;
}

void oce_glass(const float *rects, size_t count, bool dark) {
    if (!count && !glassCards.count) return;
    NSWindow *window = namedWindow(@"OCE Quick");
    NSView *content = window.contentView;
    if (glassWindow != window || !count) {
        for (OCEGlass *view in glassCards) [view removeFromSuperview];
        glassCards = nil;
        glassWindow = window;
    }
    if (window.hasShadow != (count == 0)) window.hasShadow = count == 0;
    if (!count || !content.superview) return;
    if (!glassCards) glassCards = [NSMutableArray array];
    while (glassCards.count > count) {
        [glassCards.lastObject removeFromSuperview];
        [glassCards removeLastObject];
    }
    NSAppearance *appearance = [NSAppearance appearanceNamed:dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    for (size_t i = 0; i < count; i++) {
        const float *r = rects + 5*i;
        if (i == glassCards.count) {
            OCEGlass *glass = [[OCEGlass alloc] initWithFrame:NSZeroRect];
            glass.material = NSVisualEffectMaterialPopover;
            glass.blendingMode = NSVisualEffectBlendingModeBehindWindow;
            glass.state = NSVisualEffectStateActive;
            glass.maskImage = cardMask();
            [content.superview addSubview:glass positioned:NSWindowBelow relativeTo:content];
            [glassCards addObject:glass];
        }
        OCEGlass *glass = glassCards[i];
        NSRect frame = NSMakeRect(r[0], content.isFlipped ? r[1] : NSHeight(content.bounds)-r[1]-r[3], r[2], r[3]);
        frame = [content convertRect:frame toView:content.superview];
        if (!NSEqualRects(frame, glass.frame)) glass.frame = frame;
        if (glass.alphaValue != r[4]) glass.alphaValue = r[4];
        if (glass.appearance != appearance) glass.appearance = appearance;
    }
}

static NSSize editorSize;
static CGFloat fullHeight;

static CGFloat drawerLimit(NSRect visible) {
    return MIN(fullHeight, NSHeight(visible) - 24);
}

float oce_quick_height(void) {
    NSScreen *screen = namedWindow(@"OCE Quick").screen ?: NSScreen.mainScreen;
    return screen ? drawerLimit(screen.visibleFrame) : fullHeight;
}

// Reserve room below the editor before any query runs. AppKit's y-axis points up.
static void placeQuickWindow(NSWindow *window, NSScreen *screen) {
    static __weak NSWindow *positionedEditor;
    NSRect visible = screen.visibleFrame;
    NSSize size = window.frame.size;
    // AppKit keeps the top-left point on content height changes. Only place
    // the editor once, when transitioning from the narrower connection picker.
    BOOL editor = size.width == editorSize.width;
    if (editor && positionedEditor == window) return;
    positionedEditor = editor ? window : nil;
    CGFloat top = NSMidY(visible) + size.height / 2;
    if (editor) {
        top = MAX(NSMidY(visible) + editorSize.height / 2,
                  NSMinY(visible) + drawerLimit(visible) + 12);
        top = MIN(top, NSMaxY(visible) - 12);
    }
    [window setFrameOrigin:NSMakePoint(round(NSMidX(visible) - size.width / 2),
                                       round(top - size.height))];
}

@interface OCEActions : NSObject
@property(nonatomic,strong) NSStatusItem *item;
@property(nonatomic) BOOL background;
@end
static OCEActions *actions;
static EventHotKeyRef hotKey;
static EventHandlerRef handler;
static const EventHotKeyID shortcut = { 'OCEQ', 1 };

@implementation OCEActions
- (void)openQuick:(id)sender { postAction(1); }
- (void)openMain:(id)sender { postAction(2); }
- (void)quit:(id)sender { postAction(3); }
- (void)click:(NSStatusBarButton *)sender {
    NSEvent *event = NSApp.currentEvent;
    if (event.type != NSEventTypeRightMouseUp && !(event.modifierFlags & NSEventModifierFlagControl)) {
        [self openQuick:sender];
        return;
    }
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"OCE"];
    [menu addItemWithTitle:@"快捷查询" action:@selector(openQuick:) keyEquivalent:@""].target = self;
    [menu addItemWithTitle:@"打开主窗口" action:@selector(openMain:) keyEquivalent:@""].target = self;
    [menu addItem:NSMenuItem.separatorItem];
    [menu addItemWithTitle:@"退出 OCE…" action:@selector(quit:) keyEquivalent:@""].target = self;
    [menu popUpMenuPositioningItem:nil atLocation:NSMakePoint(0, sender.bounds.size.height) inView:sender];
}
- (void)resized:(NSNotification *)note {
    NSWindow *window=note.object;
    if (![window.title isEqualToString:@"OCE Quick"] || !window.screen) return;
    placeQuickWindow(window, window.screen);
}
- (void)unhidden:(NSNotification *)note {
    if (self.background && !namedWindow(@"OCE Quick")) postAction(2);
}
@end

static OSStatus keyPressed(EventHandlerCallRef next, EventRef event, void *userData) {
    (void)next; (void)userData;
    EventHotKeyID key;
    if (GetEventParameter(event,kEventParamDirectObject,typeEventHotKeyID,NULL,sizeof(key),NULL,&key) != noErr ||
        key.signature != shortcut.signature || key.id != shortcut.id) return eventNotHandledErr;
    postAction(1);
    return noErr;
}
int oce_start(Notify callback, float width, float height, float full) {
    editorSize = NSMakeSize(width, height);
    fullHeight = full;
    actions = [OCEActions new];
    notify = callback;
    [NSNotificationCenter.defaultCenter addObserver:actions selector:@selector(unhidden:)
        name:NSApplicationDidUnhideNotification object:NSApp];
    [NSNotificationCenter.defaultCenter addObserver:actions selector:@selector(resized:)
        name:NSWindowDidResizeNotification object:nil];
    EventTypeSpec type = { kEventClassKeyboard, kEventHotKeyPressed };
    return InstallEventHandler(GetApplicationEventTarget(), keyPressed, 1, &type, NULL, &handler);
}
bool oce_reduce_motion(void) {
    return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
}

// Keep the old binding live until the new one is registered and saved.
static EventHotKeyRef pendingKey;
int oce_prepare_key(unsigned char key, unsigned char mask) {
    static const UInt32 codes[] = {
        kVK_ANSI_A,kVK_ANSI_B,kVK_ANSI_C,kVK_ANSI_D,kVK_ANSI_E,kVK_ANSI_F,
        kVK_ANSI_G,kVK_ANSI_H,kVK_ANSI_I,kVK_ANSI_J,kVK_ANSI_K,kVK_ANSI_L,
        kVK_ANSI_M,kVK_ANSI_N,kVK_ANSI_O,kVK_ANSI_P,kVK_ANSI_Q,kVK_ANSI_R,
        kVK_ANSI_S,kVK_ANSI_T,kVK_ANSI_U,kVK_ANSI_V,kVK_ANSI_W,kVK_ANSI_X,
        kVK_ANSI_Y,kVK_ANSI_Z,kVK_ANSI_0,kVK_ANSI_1,kVK_ANSI_2,kVK_ANSI_3,
        kVK_ANSI_4,kVK_ANSI_5,kVK_ANSI_6,kVK_ANSI_7,kVK_ANSI_8,kVK_ANSI_9
    };
    if (!handler || pendingKey) return paramErr;
    UInt32 code;
    if (key >= 'A' && key <= 'Z') code = codes[key-'A'];
    else if (key >= '0' && key <= '9') code = codes[26+key-'0'];
    else return paramErr;
    UInt32 mods = (mask&1 ? controlKey : 0) | (mask&2 ? optionKey : 0)
                | (mask&4 ? shiftKey : 0) | (mask&8 ? cmdKey : 0);
    CFArrayRef items = NULL;
    if (CopySymbolicHotKeys(&items) == noErr && items) {
        for (NSDictionary *entry in CFBridgingRelease(items)) {
            if ([entry[(__bridge NSString *)kHISymbolicHotKeyEnabled] boolValue] &&
                [entry[(__bridge NSString *)kHISymbolicHotKeyCode] unsignedIntValue] == code &&
                [entry[(__bridge NSString *)kHISymbolicHotKeyModifiers] unsignedIntValue] == mods)
                return eventHotKeyExistsErr;
        }
    }
    EventHotKeyRef candidate = NULL;
    OSStatus result = RegisterEventHotKey(code, mods, shortcut, GetApplicationEventTarget(),
                                         kEventHotKeyExclusive, &candidate);
    if (result == noErr) pendingKey = candidate;
    return result;
}
void oce_finish_key(bool commit) {
    if (commit) {
        if (hotKey) UnregisterEventHotKey(hotKey);
        hotKey = pendingKey;
    } else if (pendingKey) UnregisterEventHotKey(pendingKey);
    pendingKey = NULL;
}
void oce_icon(bool enabled, const unsigned char *png, size_t length) {
    if (actions.item) {
        [NSStatusBar.systemStatusBar removeStatusItem:actions.item];
        actions.item = nil;
    }
    if (!enabled) return;
    actions.item = [NSStatusBar.systemStatusBar statusItemWithLength:NSSquareStatusItemLength];
    NSImage *icon = [[NSImage alloc] initWithData:[NSData dataWithBytes:png length:length]];
    icon.size = NSMakeSize(19, 19);
    NSStatusBarButton *button = actions.item.button;
    button.image = icon;
    button.toolTip = @"OCE · 快捷查询";
    button.target = actions;
    button.action = @selector(click:);
    [button sendActionOn:NSEventMaskLeftMouseUp | NSEventMaskRightMouseUp];
}
void oce_forget_icon(void) {
    // Clear only AppKit's saved visibility and position for this item.
    if (actions.item) actions.item.autosaveName = nil;
}
void oce_background(void) {
    actions.background = YES;
    [NSApp hide:nil];
}
void oce_focus(bool quick) {
    NSWindow *main = namedWindow(@"OCE");
    NSWindow *window = quick ? namedWindow(@"OCE Quick") : main;
    if (!window) return;
    if (!quick) actions.background = NO;
    if (quick && actions.background) [main orderOut:nil];
    if (quick) {
        NSScreen *screen = NSScreen.mainScreen;
        for (NSScreen *s in NSScreen.screens)
            if (NSPointInRect(NSEvent.mouseLocation, s.frame)) screen = s;
        placeQuickWindow(window, screen);
        window.collectionBehavior = NSWindowCollectionBehaviorMoveToActiveSpace | NSWindowCollectionBehaviorFullScreenAuxiliary;
        window.level = NSFloatingWindowLevel;
    }
    [NSApp unhide:nil];
    if (quick && actions.background) [main orderOut:nil];
    [NSApp activateIgnoringOtherApps:YES];
    if (window.miniaturized) [window deminiaturize:nil];
    [window makeKeyAndOrderFront:nil];
}
void oce_stop(void) {
    notify = NULL;
    if (hotKey) UnregisterEventHotKey(hotKey);
    if (handler) RemoveEventHandler(handler);
    hotKey = NULL;
    handler = NULL;
    [NSNotificationCenter.defaultCenter removeObserver:actions];
    oce_icon(false,NULL,0);
    actions = nil;
}

#ifdef OCE_MIRROR
#import <QuartzCore/CALayer.h>
static BOOL transparentMetal(CALayer *layer) {
    if ([layer isKindOfClass:NSClassFromString(@"CAMetalLayer")]) return !layer.opaque;
    for (CALayer *child in layer.sublayers)
        if (transparentMetal(child)) return YES;
    return NO;
}
int oce_test(int action) {
    static NSPoint editorOrigin;
    switch (action) {
        case 1: [actions.item.button performClick:nil]; return actions.item != nil;
        case 2: [actions openMain:nil]; return 1;
        case 3: [actions quit:nil]; return 1;
        case 4: {
            EventRef e;
            if(CreateEvent(NULL,kEventClassKeyboard,kEventHotKeyPressed,0,kEventAttributeNone,&e))return 0;
            SetEventParameter(e,kEventParamDirectObject,typeEventHotKeyID,sizeof(shortcut),&shortcut);
            OSStatus result = SendEventToEventTarget(e, GetApplicationEventTarget());
            ReleaseEvent(e);
            return result==noErr && hotKey!=NULL;
        }
        case 5: {
            NSWindow *window=namedWindow(@"OCE Quick");
            NSLog(@"quick size %@, key=%d",NSStringFromSize(window.frame.size),window.isKeyWindow);
            if (getenv("GLASS_CHECK")) {
                OCEGlass *glass = glassCards.firstObject;
                NSLog(@"glass cards=%lu frame=%@", (unsigned long)glassCards.count, NSStringFromRect(glass.frame));
                if (glass.window != window || !glass.maskImage || !glass.visibleRect.size.width ||
                    glass.blendingMode != NSVisualEffectBlendingModeBehindWindow) return 0;
            }
            return window.isVisible && window.isKeyWindow;
        }
        case 15: {
            static EventHotKeyRef occupied;
            EventHotKeyID testID = { 'TEST', 99 };
            return RegisterEventHotKey(kVK_ANSI_8, controlKey|optionKey|cmdKey, testID,
                    GetApplicationEventTarget(), 0, &occupied) == noErr;
        }
        case 10: [namedWindow(@"OCE") makeKeyAndOrderFront:nil]; return 1;
        case 14: {
            NSWindow *w=namedWindow(@"OCE Quick");
            NSLog(@"editor after blur: visible=%d key=%d mainKey=%d",w.isVisible,w.isKeyWindow,namedWindow(@"OCE").isKeyWindow);
            return w.isVisible && !w.isKeyWindow && w.frame.size.width == 548;
        }
        case 11: return namedWindow(@"OCE Quick").isVisible;
        case 12: {
            NSRect frame = namedWindow(@"OCE Quick").frame;
            editorOrigin = NSMakePoint(NSMinX(frame), NSMaxY(frame));
            return !glassCards.count && NSEqualSizes(frame.size, editorSize);
        }
        case 17: {
            NSWindow *w = namedWindow(@"OCE");
            return w.opaque && !w.titlebarAppearsTransparent && w.backgroundColor.alphaComponent == 1;
        }
        case 16: {
            NSWindow *w = namedWindow(@"OCE Quick");
            NSPoint origin = NSMakePoint(NSMinX(w.frame), NSMaxY(w.frame));
            NSLog(@"drawer height %.0f, top left %@ -> %@", NSHeight(w.frame),
                  NSStringFromPoint(editorOrigin), NSStringFromPoint(origin));
            BOOL transparent = !w.opaque && w.backgroundColor.alphaComponent == 0
                && transparentMetal(w.contentView.layer);
            NSLog(@"quick transparent=%d", transparent);
            BOOL stable = transparent && w.isVisible && NSHeight(w.frame) == round(oce_quick_height())
                && fabs(origin.x-editorOrigin.x) <= 1 && fabs(origin.y-editorOrigin.y) <= 1;
            if (stable && getenv("MOVE_CHECK")) {
                // Exercise the same AppKit size changes used when closing and reopening results.
                NSSize expanded = w.contentView.frame.size;
                [w setContentSize:editorSize];
                stable = NSEqualPoints(origin, NSMakePoint(NSMinX(w.frame), NSMaxY(w.frame)));
                [w setContentSize:expanded];
                stable = stable && NSEqualPoints(origin, NSMakePoint(NSMinX(w.frame), NSMaxY(w.frame)));
            }
            return stable;
        }
        case 13:
        case 8:
        case 9: {
            NSWindow *w=namedWindow(@"OCE Quick");
            if (!w.isKeyWindow) return 0;
            if (action == 9 && getenv("MOVE_CHECK")) {
                NSRect area = w.screen.visibleFrame;
                NSPoint moved = NSMakePoint(NSMinX(area) + 36, NSMaxY(area) - 24);
                [w setFrameTopLeftPoint:moved];
                if (fabs(NSMinX(w.frame)-moved.x) > 1 || fabs(NSMaxY(w.frame)-moved.y) > 1) return 0;
            }
            NSString *keys=action==13?@"\x1b":action==8 ? @"\r" : @"select 42 as answer;";
            const unsigned short codes[]={1,14,37,14,8,17,49,21,19,49,0,1,49,0,45,1,13,14,15,41};
            for (NSUInteger j=0;j<keys.length;j++) {
                NSString *ch=[keys substringWithRange:NSMakeRange(j,1)];
                for (int i=0;i<2;i++){
                    NSEvent *e=[NSEvent keyEventWithType:i?NSEventTypeKeyUp:NSEventTypeKeyDown
                        location:NSZeroPoint modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
                        windowNumber:w.windowNumber context:nil characters:ch charactersIgnoringModifiers:ch
                        isARepeat:NO keyCode:action==13?kVK_Escape:action==8?kVK_Return:codes[j]];
                    [NSApp postEvent:e atStart:NO];
                }
            }
            return 1;
        }
        case 6: return namedWindow(@"OCE").isVisible && !NSApp.hidden;
        case 7: return actions.item!=nil;
        default: return 0;
    }
}
#endif
