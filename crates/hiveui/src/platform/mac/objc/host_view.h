#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

@interface NSPasteboard (Hive)
- (NSArray *)getFilePaths;
@end

/// HiveHostView is the Content view of a Hive window.
// It is backed by a Metal CALayer.
@interface HiveHostView : NSView <CALayerDelegate, NSTextInputClient>
- (HiveHostView *)initWithFrame:(NSRect)frame
                    metalDevice:(id)metalDevice
             enableTitlebarDrag:(BOOL)enableTitlebarDrag
                       testMode:(BOOL)testMode;
- (void)setAsyncCallback:(BOOL)shouldAsync;
- (void)setPresentsWithTransaction:(BOOL)presentsWithTransaction;
- (BOOL)keyDownImpl:(NSEvent *)event;
@end
