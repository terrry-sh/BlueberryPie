#import <Foundation/Foundation.h>
extern int applepie_functional_run(const char *request, const char *result);

int main(int argc, char **argv) {
    @autoreleasepool {
        NSURL *documents = [[[NSFileManager defaultManager] URLsForDirectory:NSDocumentDirectory
            inDomains:NSUserDomainMask] firstObject];
        NSURL *folder = [documents URLByAppendingPathComponent:@"applepie-functional"];
        NSURL *request = [folder URLByAppendingPathComponent:@"request.json"];
        NSURL *result = [folder URLByAppendingPathComponent:@"result.json"];
        NSURL *started = [folder URLByAppendingPathComponent:@"started.txt"];
        NSData *data = [NSData dataWithContentsOfURL:request];
        NSDictionary *payload = data ? [NSJSONSerialization JSONObjectWithData:data options:0 error:nil] : nil;
        NSString *runID = [payload isKindOfClass:[NSDictionary class]] ? payload[@"run_id"] : nil;
        if (![runID isKindOfClass:[NSString class]]) return 2;
        if (![runID writeToURL:started atomically:YES encoding:NSUTF8StringEncoding error:nil]) return 2;
        return applepie_functional_run(request.path.fileSystemRepresentation,
                                       result.path.fileSystemRepresentation);
    }
}
