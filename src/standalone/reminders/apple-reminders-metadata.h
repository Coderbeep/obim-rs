// From Obim’s native Reminders bridge, copyright (c) 2026 Coderbeep. See licenses/Obim-MIT.
#import <Foundation/Foundation.h>
#import <EventKit/EventKit.h>

NS_ASSUME_NONNULL_BEGIN
NSDictionary *ObimReadReminderMetadata(EKCalendar *calendar, NSArray<EKReminder *> *reminders);
NSDictionary *ObimWriteReminderMetadata(EKCalendar *calendar, NSArray<EKReminder *> *reminders, NSDictionary *mutation);
NSDictionary *ObimPreflightReminderMetadata(EKCalendar *calendar, NSArray<EKReminder *> *reminders, NSDictionary *mutation);
BOOL ObimReminderMetadataSelfTest(void);
NS_ASSUME_NONNULL_END
